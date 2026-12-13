use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::fe::{FeEnv, FrontEnd, MovieRequest, screens};
use crate::game::values::UiValues;

pub const ATTRACT_SECONDS: f64 = 30.0;
pub const BOOT_MOVIE: &str = "boot_movie_eng";
pub const ATTRACT_MOVIE: &str = "intromovie";
pub const ESRB_BINDING: &str = "db_boot_esrb";
const LOGO_DATA: &str = "dp_boot_logo_screen_data";
pub const ESRB_READY: &str = "dp_boot_esrb_ready";

const BOOT_LOGO_STARTED: u16 = 0x2F;
const BOOT_FLOW_STARTED: u16 = 0x30;
const BOOT_SKIP_INTRO: u16 = 0x31;
const BACKGROUND_TRANSITION: u16 = 0x2E;
/// With `skip-intros`: seconds the screen stays black and the music silent once the main menu's up (its music and its
/// background settling), then the seconds of the fade in.
const STARTUP_HOLD_S: f64 = 1.0;
const STARTUP_FADE_S: f64 = 1.5;
/// …the black held for the main menu at most this long (seconds of updates), then it fades all the same.
const STARTUP_WAIT_MAX_S: f64 = 6.0;
const STARTUP_STEP_S: f64 = 1.0 / 30.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EsrbValues {
    pub played: bool,
    pub handle_input: bool,
    pub play_intro: bool,
    pub attract_started: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Esrb {
    pub played: bool,
    pub started: bool,
    pub bound: bool,
}

#[derive(Clone, Debug)]
pub struct BootFlow {
    pub attract_off: bool,
    pub attract: f64,
    pub play_intro: bool,
    pub handle_input: bool,
    pub signed_in: bool,
    pub esrb: Option<Esrb>,
    pub esrb_values: EsrbValues,
    pub auto_start: bool,
    /// Set by the shell when the `skip-intros` mod is enabled in the launcher.
    pub skip_intros: bool,
    /// Seconds left of the startup's black screen and fade in (`skip-intros`).
    pub startup_left: f64,
}

impl BootFlow {
    pub fn new() -> Self {
        Self::of(ssx_assets::data_roots::title_update().is_some())
    }

    pub fn of(title_update: bool) -> Self {
        BootFlow {
            attract_off: true,
            attract: ATTRACT_SECONDS,
            play_intro: false,
            handle_input: false,
            signed_in: false,
            esrb: title_update.then(Esrb::default),
            esrb_values: EsrbValues::default(),
            auto_start: false,
            skip_intros: false,
            startup_left: 0.0,
        }
    }
}

impl Default for BootFlow {
    fn default() -> Self {
        Self::new()
    }
}

pub fn set_launch_data(values: &mut UiValues, skip_intro: bool) {
    values.set_bool(BOOT_SKIP_INTRO, skip_intro);
}

pub fn activate(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.screen = screens::id::BOOT;
    if env.values.bool(BOOT_LOGO_STARTED) {
        if let Some(e) = fe.boot.esrb.as_mut() {
            let v = fe.boot.esrb_values;
            e.played = v.played;
            fe.boot.handle_input = v.handle_input;
            fe.boot.play_intro = v.play_intro;
            fe.boot.attract_off = v.attract_started;
        }
        if fe.boot.skip_intros && !env.values.bool(BOOT_FLOW_STARTED) {
            // `skip-intros`: the title screen after the ESRB notice starts by itself, still under the black.
            fe.boot.play_intro = false;
            fe.boot.handle_input = false;
            fe.boot.attract_off = true;
            fe.boot.auto_start = true;
        }
        return;
    }
    env.values.set_bool(BOOT_LOGO_STARTED, true);
    crate::game::fe::settings::init_values(env.values, &fe.audio_store);
    if fe.boot.skip_intros {
        // Port mod (the `skip-intros` mod enabled): no EA logo movie and no start screen (and no ESRB notice to see);
        // the boot starts by itself and goes on to the main menu, under the startup's black.
        fe.boot.play_intro = false;
        fe.boot.handle_input = false;
        fe.boot.startup_left = STARTUP_HOLD_S + STARTUP_FADE_S;
        if fe.boot.esrb.is_some() {
            // The title update's boot screen goes through its ESRB notice before it takes any other screen: the
            // notice is served and ended as soon as it starts (under the black), and the title screen it leads to
            // starts by itself (see the reactivation above).
            fe.publish.push(ESRB_READY.into());
        } else {
            fe.boot.auto_start = true;
        }
        startup_fade(fe, 0.0);
        fe.note("boot: the logo movie and the start screen are skipped");
    } else if !env.values.bool(BOOT_SKIP_INTRO) {
        fe.queue_movie(MovieRequest { can_stop: false, ..MovieRequest::new(BOOT_MOVIE, "boot") });
        fe.note(format!("FLOW_PlayMovie {BOOT_MOVIE}"));
        fe.boot.play_intro = false;
        fe.boot.handle_input = false;
        fe.publish.push(LOGO_DATA.into());
    } else {
        fe.boot.play_intro = true;
        fe.boot.handle_input = true;
        fe.boot.attract_off = false;
        fe.publish.push(LOGO_DATA.into());
        if fe.boot.esrb.is_some() {
            fe.publish.push(ESRB_READY.into());
        }
    }
    env.nav_events.push("backgroundcontainer_enable".into());
}

pub fn update(fe: &mut FrontEnd, env: &mut FeEnv, dt: f64) {
    if fe.boot.startup_left > 0.0 {
        startup_fade(fe, dt);
    }
    if let Some(e) = fe.boot.esrb.as_mut()
        && !e.played
    {
        if e.bound && e.started {
            e.started = false;
            esrb_done(fe, env);
        }
        return;
    }
    if std::mem::take(&mut fe.boot.auto_start) && !env.values.bool(BOOT_FLOW_STARTED) {
        action(fe, env, "A_BootStart", 0.0);
        return;
    }
    if fe.boot.attract_off || env.values.bool(BOOT_FLOW_STARTED) {
        return;
    }
    fe.boot.attract -= dt;
    if fe.boot.attract - dt <= 0.0 {
        fe.queue_movie(MovieRequest::new(ATTRACT_MOVIE, "attract"));
        fe.note(format!("FLOW_PlayMovie {ATTRACT_MOVIE} (attract)"));
        fe.boot.attract_off = true;
        fe.boot.handle_input = false;
        fe.boot.play_intro = false;
        fe.publish.push(LOGO_DATA.into());
    }
}

fn esrb_done(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.boot.esrb_values = EsrbValues { played: true, handle_input: true, play_intro: true, attract_started: false };
    fe.note("the ESRB notice is done: go_to_title_screen");
    env.nav_events.push("go_to_title_screen".into());
}

pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str, param: f64) {
    match action {
        "A_BootStart" => {
            // PORT(choice): a start without a device (`OnStartPressed` without an argument — a package's boot logo
            // whose button the pointer clicked; the disc's `mcNextButton` hears no pointer, as on the console — the
            // parameter is NaN, which the game's conversion makes controller 0) signs in the PC's keyboard and pointer
            // (device 4), so that no absent pad 0 is taken for the player's; the 360 has no pointer: its mouse device
            // is never connected and its Scaleform root drops pointer events (mouse cursor count 0).
            let device = if param.is_nan() { i32::from(crate::game::input::KEYBOARD_DEVICE) } else { param as i32 };
            start(fe, env, device);
            env.values.set_int(BACKGROUND_TRANSITION, 1);
            env.values.set_bool(BOOT_FLOW_STARTED, true);
        }
        "A_GameMovie" => {
            if fe.boot.esrb.is_some_and(|e| !e.played) {
                fe.publish.push(ESRB_READY.into());
            } else {
                fe.boot.play_intro = true;
                fe.boot.handle_input = true;
                fe.publish.push(LOGO_DATA.into());
            }
            fe.boot.attract_off = false;
            fe.boot.attract = ATTRACT_SECONDS;
        }
        "A_BootESRBStart" => {
            if let Some(e) = fe.boot.esrb.as_mut() {
                e.started = true;
                fe.note("the ESRB notice starts");
            }
        }
        "A_BootESRBDone" if fe.boot.esrb.is_some() => esrb_done(fe, env),
        _ => {}
    }
}

pub fn bind(fe: &mut FrontEnd, bound: bool) {
    if let Some(e) = fe.boot.esrb.as_mut() {
        e.bound = bound;
        fe.note(if bound { "the ESRB notice's view is bound" } else { "the ESRB notice's view is unbound" });
    }
}

/// The startup's black (0 none, 1 all black), as the shell's top overlay draws it over everything (`skip-intros`).
static STARTUP_BLACK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The startup's black put up at once (`skip-intros`, as the game starts): nothing of the menus shows before its
/// fade in, not even the frames before the boot screen starts the fade.
pub fn startup_cover() {
    STARTUP_BLACK.store(1.0f32.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

pub fn startup_black() -> f32 {
    f32::from_bits(STARTUP_BLACK.load(std::sync::atomic::Ordering::Relaxed))
}

/// The startup's black screen, then its fade in, with the music's gain following the picture (`skip-intros`).
/// An update's time counts at most `STARTUP_STEP_S`, so the long first frames while the game loads do not use it up.
fn startup_fade(fe: &mut FrontEnd, dt: f64) {
    // (the black held till the main menu's up, then a moment more while it settles, then the fade: never a fade over
    // a screen still loading)
    // (but no longer than a few seconds' wait in all, nor over a question (a damaged save's): those go on regardless)
    static WAITED: std::sync::Mutex<f64> = std::sync::Mutex::new(0.0);
    let waited = WAITED.lock().map_or(f64::MAX, |mut w| {
        *w += dt.min(STARTUP_STEP_S);
        *w
    });
    let ready = fe.screen == crate::game::fe::screens::id::MAIN_MENU
        || !fe.popups.stack.is_empty()
        || waited >= STARTUP_WAIT_MAX_S;
    let dt = if ready { dt } else { 0.0 };
    fe.boot.startup_left = (fe.boot.startup_left - dt.min(STARTUP_STEP_S)).max(0.0);
    let black = (fe.boot.startup_left / STARTUP_FADE_S).clamp(0.0, 1.0) as f32;
    STARTUP_BLACK.store(black.to_bits(), std::sync::atomic::Ordering::Relaxed);
    if fe.boot.startup_left <= 0.0 {
        fe.note("boot: the startup fade in is over");
    }
}

fn start(fe: &mut FrontEnd, env: &mut FeEnv, device: i32) {
    if env.values.bool(BOOT_FLOW_STARTED) {
        return;
    }
    env.values.set_int(0x229, device);
    env.values.set_bool(0x22A, true);
    fe.note(format!("message 0xDD9DA034; controller {device}"));
    // PORT(choice): the profile the launcher started the game on counts as signed in on the pad that pressed START (a
    // game always has one: `--profile`, the active one, or `--save FILE`'s); the console asks the dashboard's sign-in
    // here (`XamUserGetSigninState` via 0x8287CBF8; none: the popup `profile_signin`, then the lead load's dialog 0xF
    // with `XamShowSigninUI`), which the launcher's profiles stand in for, so neither is reached.
    fe.boot.signed_in = true;
    fe.note("FE manager event 10 (message 0xBA30389A)");
    crate::game::fe::flow::signed_in(fe, env, device);
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx) -> Value {
    let o = Value::Object(cx.new_object());
    let _ = cx.set_member(&o, "bShouldPlayScreenIntro", Value::Bool(fe.boot.play_intro));
    let _ = cx.set_member(&o, "bShouldScreenHandleInput", Value::Bool(fe.boot.handle_input));
    o
}

pub fn esrb_ready(fe: &FrontEnd) -> Option<Value> {
    fe.boot.esrb.map(|_| Value::Bool(true))
}
