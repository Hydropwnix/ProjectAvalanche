//! The shell's frame: the player's presses, the script and the movies, the
//! stage, the UI's update and requests, the front end's audio.

use std::time::Instant;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::{
    GameUiRes, KeyboardStart, LAUNCH_BOOT_WAIT, PadSlots, Shell, Stage, UiPipelinesReady, WorldCheck, input_frames,
    screenshot,
};
use crate::shell::game_level;
use ssx_bevy_audio::music::frontend::FrontEndAudio;

/// A PC keyboard while a text field of the port's screens has the focus (`multiplayer.md` §10.4).
#[derive(SystemParam)]
pub(super) struct TextKeys<'w, 's> {
    typed: MessageReader<'w, 's, bevy::input::keyboard::KeyboardInput>,
    // (Alt+Enter's Enter is the window's, not the field's: round display1)
    alt_enter: Res<'w, super::display::AltEnter>,
    ime: MessageReader<'w, 's, bevy::window::Ime>,
    wheel: MessageReader<'w, 's, bevy::input::mouse::MouseWheel>,
    windows: Query<'w, 's, &'static mut Window, With<bevy::window::PrimaryWindow>>,
    clipboard: Option<ResMut<'w, bevy::clipboard::Clipboard>>,
}

/// The devices the UI's polls read (the gamepads by their slots) and a package's hold on the menu keys (round
/// scriptprs1, from PR #142: `MenuCapture`).
#[derive(SystemParam)]
pub(super) struct Devices<'w, 's> {
    pads: Query<'w, 's, (Entity, &'static Gamepad)>,
    slots: Res<'w, PadSlots>,
    capture: ResMut<'w, super::MenuCapture>,
}

/// The player's presses reach the front end while no level is riding; under a movie A or START asks to skip it
/// (`frontend.md` §11); F1 ends any movie. While a text field has the focus, the keyboard types into it (its text, the
/// editing keys, the window's input method's commits) and its keys are no pad buttons; pads stay buttons.
pub(super) fn shell_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut devices: Devices,
    mut shell: ResMut<Shell>,
    mut ui: ResMut<GameUiRes>,
    level: Option<Res<game_level::LevelGame>>,
    mut text: TextKeys,
) {
    let s = &mut *shell;
    // (the exit waits for the writers: no input taken)
    if s.exiting.is_some() {
        text.typed.clear();
        text.ime.clear();
        return;
    }
    // (a level's text field: a network session's chat entry; its pads' presses go to the UI through the level's input)
    let focused = s.started && ui.text_focused();
    if let Ok(mut w) = text.windows.single_mut()
        && w.ime_enabled != focused
    {
        w.ime_enabled = focused;
    }
    if focused {
        let ctrl = [KeyCode::ControlLeft, KeyCode::ControlRight, KeyCode::SuperLeft, KeyCode::SuperRight]
            .iter()
            .any(|k| keys.pressed(*k));
        let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        text_input(&mut text, &mut ui, ctrl, shift);
        wheel(&mut text.wheel, &mut ui);
        if ctrl
            && keys.just_pressed(KeyCode::KeyV)
            && let Some(clipboard) = text.clipboard.as_deref_mut()
        {
            paste(clipboard, &mut ui);
        }
    } else {
        text.typed.clear();
        text.ime.clear();
        text.wheel.clear();
    }
    if !s.started {
        return;
    }
    // every device's frame to the UI's polls; a level that rides has Escape as the keyboard's START (Enter is the
    // ride's)
    let start =
        if level.as_ref().is_some_and(|l| l.takes_input()) { KeyboardStart::Level } else { KeyboardStart::Menus };
    // (round scriptprs1, from PR #142; round prmods1, from PR #148) the menu keys a package holds: Escape and a pad's
    // Start are the ways out no package holds, the screens that are no game screen for it and every change between the
    // menus and a level let every hold go
    let way_out = if keys.just_pressed(KeyCode::Escape) {
        Some("Escape")
    } else if devices.pads.iter().any(|(_, p)| p.just_pressed(GamepadButton::Start)) {
        Some("a pad's Start")
    } else {
        None
    };
    let capture = &mut *devices.capture;
    let place = super::capture::place(&ui, level.as_deref());
    capture.frame(way_out, super::capture::shut(&ui, s.movie.is_some()), place);
    // (the Enhanced Menus mod's input (its PlayStation prompts, Enter as A, its menus' added buttons) only with it;
    // the test peak's Y on its own when only that's asked for)
    let showcase = ssx_core::rider_showcase::enabled();
    if showcase {
        super::pads::note_pads(&keys, &devices.pads);
    }
    let m = &mut s.mod_input;
    let menus = start == KeyboardStart::Menus && !capture.held();
    let added = menus && (showcase || ssx_assets::content::data::dev_peak::enabled());
    input_frames(&mut ui, &keys, &devices.pads, &devices.slots, start, capture, |ui, device, f| {
        if added {
            m.frame(ui, device, f);
        }
    });
    if menus && showcase {
        // (the Custom Event Menus mod: Delete on one of the player's own boards in the shop deletes it)
        if keys.just_pressed(KeyCode::Delete)
            && !focused
            && let Some(fe) = ui.fe.as_mut()
        {
            ssx_ui::game::fe::equipment::take_shop_delete(fe);
        }
        // (presses put in for the player (A on Start Run as the gear steps come up: down, up onto it, A), one a frame)
        if let Some((b, device)) = ssx_ui::game::fe::equipment::next_queued_press() {
            ui.press(device, b);
        }
        s.mod_input.repeat(&mut ui, &keys, &devices.pads, focused);
        super::mod_input::wheel_bumper(&devices.pads, &mut ui);
        super::mod_input::glide_wheel(&keys, &devices.pads, focused, &mut ui);
    }
    if start == KeyboardStart::Level {
        return;
    }
    if keys.just_pressed(KeyCode::F1) && s.movie.is_some() {
        s.movie = None;
        s.movie_ended = ui.fe.as_ref().map(|x| x.movie_serial);
        s.host.finish_movie(&mut ui);
    }
}

/// Ctrl+V: the clipboard's text typed into the field, at most the longest field's characters ([`MAX_PASTE`]); each
/// character as a typed one (a full field or a character no font draws is refused).
fn paste(clipboard: &mut bevy::clipboard::Clipboard, ui: &mut GameUiRes) {
    use ssx_ui::game::fe::ava::keyboard::TextInput as T;
    match clipboard.fetch_text().poll_result() {
        Some(Ok(text)) => {
            let typed = text.chars().filter(|c| !c.is_control()).take(MAX_PASTE);
            typed.for_each(|c| ui.text_input(T::Char(c)));
        }
        Some(Err(e)) => warn!("shell: the clipboard: {e}"),
        None => {}
    }
}

/// The characters Ctrl+V types at most: the keyboard's longest field (`keyboard::MAX_LEN`).
const MAX_PASTE: usize = ssx_ui::game::fe::ava::keyboard::MAX_LEN;

/// The keyboard's presses (repeats included) as text ([`key_text`]); the input method's committed text. With Ctrl held a
/// key types nothing (Ctrl+V pastes).
fn text_input(text: &mut TextKeys, ui: &mut GameUiRes, ctrl: bool, shift: bool) {
    use bevy::input::ButtonState;
    use ssx_ui::game::fe::ava::keyboard::TextInput as T;
    for e in text.alt_enter.typed(text.typed.read_with_id()) {
        if ctrl {
            continue;
        }
        if e.state == ButtonState::Pressed {
            for i in key_text(e.key_code, e.text.as_deref(), shift) {
                ui.text_input(i);
            }
        }
    }
    for e in text.ime.read() {
        if let bevy::window::Ime::Commit { value, .. } = e {
            value.chars().filter(|c| !c.is_control()).for_each(|c| ui.text_input(T::Char(c)));
        }
    }
}

/// The mouse's wheel over an entry whose requester has more lines (the chat's older ones): a line a notch.
fn wheel(wheel: &mut MessageReader<bevy::input::mouse::MouseWheel>, ui: &mut GameUiRes) {
    use ssx_ui::game::fe::ava::keyboard::{LineKey as L, TextInput as T};
    for e in wheel.read() {
        if e.y != 0.0 {
            ui.text_input(T::Line(if e.y > 0.0 { L::Older } else { L::Newer }));
        }
    }
}

/// A key press as text input: the editing keys by their key, any other key by the characters it types (control
/// characters dropped).
// PORT(choice): Enter confirms and Escape cancels a text field, Backspace / Delete / Left / Right / Home / End edit it,
// Tab (with Shift: back), Page Up / Page Down and Up / Down are the requester's (the chat's channels, its older lines
// and the line picked);
// the game has no text entry and no keyboard text.
pub(super) fn key_text(
    key: KeyCode,
    text: Option<&str>,
    shift: bool,
) -> Vec<ssx_ui::game::fe::ava::keyboard::TextInput> {
    use ssx_ui::game::fe::ava::keyboard::{LineKey as L, TextInput as T};
    let edit = match key {
        KeyCode::Backspace => T::Backspace,
        KeyCode::Delete => T::Delete,
        KeyCode::ArrowLeft => T::Left,
        KeyCode::ArrowRight => T::Right,
        KeyCode::Home => T::Home,
        KeyCode::End => T::End,
        KeyCode::Enter | KeyCode::NumpadEnter => T::Enter,
        KeyCode::Escape => T::Escape,
        KeyCode::Tab => T::Line(if shift { L::Previous } else { L::Next }),
        KeyCode::PageUp => T::Line(L::Older),
        KeyCode::PageDown => T::Line(L::Newer),
        KeyCode::ArrowUp => T::Line(L::Up),
        KeyCode::ArrowDown => T::Line(L::Down),
        _ => return text.unwrap_or("").chars().filter(|c| !c.is_control()).map(T::Char).collect(),
    };
    vec![edit]
}

#[derive(SystemParam)]
pub(super) struct Frame<'w, 's> {
    commands: Commands<'w, 's>,
    time: Res<'w, Time>,
    /// The wall clock (the display's settle time runs while a ride's clock is paused).
    real: Res<'w, Time<Real>>,
    scene: ResMut<'w, ssx_bevy_ui::UiScene>,
    images: ResMut<'w, Assets<Image>>,
    sprites: Query<'w, 's, (&'static mut Sprite, &'static mut Visibility)>,
    cameras: Query<'w, 's, &'static mut Camera>,
    /// The intro's picture asked of its renderer (`ssx_bevy_ui::intro`) and the graphics device's limits for its size.
    intro_picture: ResMut<'w, ssx_bevy_ui::intro::IntroPicture>,
    render_device: Option<Res<'w, bevy::render::renderer::RenderDevice>>,
    windows: Query<'w, 's, &'static Window, With<bevy::window::PrimaryWindow>>,
    ready: Res<'w, UiPipelinesReady>,
    ui_frame: Res<'w, ssx_bevy_ui::UiFrame>,
    globe: ResMut<'w, ssx_bevy_ui::globe::GlobeView>,
    fade: ResMut<'w, ssx_bevy_ui::fade::ScreenFade>,
    level: Option<ResMut<'w, game_level::LevelGame>>,
    ride: Option<Res<'w, ssx_bevy_world::ride::Ride>>,
    audio: Option<ResMut<'w, FrontEndAudio>>,
    world_check: Res<'w, WorldCheck>,
    exit: MessageWriter<'w, AppExit>,
    /// The window's close button (the window is not closed by it: `exit.rs`).
    closes: MessageReader<'w, 's, bevy::window::WindowCloseRequested>,
    /// The window's mode and its writer (`super::display`; none in a headless run).
    display: Option<ResMut<'w, super::display::DisplayState>>,
    /// The exit's other parts (`super::exit::ExitWait`).
    exit_wait: ResMut<'w, super::exit::ExitWait>,
    /// A network session (`crate::shell::live`).
    live: Option<ResMut<'w, crate::shell::live::LiveSession>>,
    /// Single player's relaunch for a script's rider (`crate::shell::relaunch`, round modworld1).
    #[cfg(feature = "scripts")]
    relaunch: Option<ResMut<'w, crate::shell::relaunch::MapRelaunch>>,
    /// The render resolution (`super::display`): the frame's viewport when it is not the window's own.
    render_scale: Option<Res<'w, super::display::RenderScale>>,
    /// The renderer has stopped (`crate::shell::device_loss`): the game's exit.
    render_stopped: Option<Res<'w, crate::shell::device_loss::RenderStopped>>,
    /// A benchmark scene's result is written: the run ends (`benchmark.rs`).
    benchmark_end: Option<Res<'w, crate::shell::benchmark::record::SceneEnd>>,
    /// Told when the exit is written (`crate::shell::device_loss`: the process's end after a lost device waits for it).
    render_stop_end: Option<ResMut<'w, crate::shell::device_loss::ShellEndsOnRenderStop>>,
    /// The script's keys and test pad buttons for the game's input (`ssx-bevy-script`'s `test_input`, round modinput1).
    #[cfg(feature = "scripts")]
    script_inputs: Option<ResMut<'w, super::ScriptInputs>>,
    /// The network session's hooks (the browser's requests, a session's end).
    #[cfg(feature = "net")]
    net: Res<'w, super::NetHooks>,
}

/// The frame's two clocks: the front end's, on which a frame after a stall counts as at most 0.1 s, and the movies',
/// on which every frame counts in full — a movie's clock is the time since it began (its voice's, bounded by that:
/// `audio.md` §16), so its pictures keep their sound's pace at any frame rate.
fn frame_clocks(time: &Time, real: &Time<Real>) -> (f64, f64) {
    (time.delta_secs_f64().min(0.1), real.delta_secs_f64())
}

/// The movies the startup and the main menu load, in their order: parsed on a thread as the game starts
/// (`Library::parse_ahead`), so the logo intro isn't held up by them (20 to 30 ms a view, and 0.2 s of components).
const STARTUP_MOVIES: &[&str] = &[
    "components/panel.gfx",
    "components/listmenu.gfx",
    "components/scrollbar.gfx",
    "components/highlight.gfx",
    "components/imageloader.gfx",
    "components/dropselector.gfx",
    "components/buttoncallout.gfx",
    "components/buttoncalloutbar.gfx",
    "components/buttonwithlabel.gfx",
    "components/button.gfx",
    "components/hud/billboardcontainer.gfx",
    "components/hud/billboards/tombstonebillboard.gfx",
    "components/hud/billboards/socialbillboardge.gfx",
    "components/eventdetails.gfx",
    "components/paginguserslist.gfx",
    "components/hud/billboards/socialbillboardfeed.gfx",
    "components/hud/billboards/socialbillboardexplore.gfx",
    "components/shadedrect.gfx",
    "components/hud/billboards/globedropindicatorsimple.gfx",
    "components/hud/billboards/globerangeindicator.gfx",
    "components/hud/billboards/ghostnamebillboard.gfx",
    "components/mainmenucell.gfx",
    "components/gridmenu.gfx",
    "components/listmenucelllarge.gfx",
    "views/tutorialpausemenu.gfx",
    "components/listmenucellbuttontext.gfx",
    "components/buttontext.gfx",
    "components/hud/tutorial_popup.gfx",
    "views/esrb.gfx",
    "views/busyiconcontainer.gfx",
    "components/loadingicon.gfx",
    "views/dimmer.gfx",
    "views/backgroundcontainer.gfx",
    "views/bootlogo.gfx",
    "views/dockfeview.gfx",
    "components/dockfe.gfx",
    "components/breadcrumbs.gfx",
    "views/activityfeedclosed.gfx",
    "assets/button_icons/button_xbox_back.dds",
    "assets/button_icons/button_xbox_a.dds",
    "assets/gamertagicons/player.dds",
];

/// The menus' other screens and their buttons' pictures, made ready behind those (`Library::make_ready`).
const MENU_MOVIES: &[&str] = &[
    "assets/button_icons/button_xbox_b.dds",
    "assets/button_icons/button_xbox_x.dds",
    "assets/button_icons/button_xbox_y.dds",
    "assets/button_icons/button_xbox_lb.dds",
    "assets/button_icons/button_xbox_rb.dds",
    "assets/button_icons/button_xbox_rs.dds",
    "views/mainmenu.gfx",
    "views/wallmenu.gfx",
    "views/explorerange.gfx",
    "views/explorepeak.gfx",
    "views/exploredrop.gfx",
    "views/equipment.gfx",
    "views/equipmentinventory.gfx",
    "views/equipmentloading.gfx",
    "views/campaignrange.gfx",
    "views/globalrange.gfx",
    "views/globalpeak.gfx",
    "views/globaldrop.gfx",
    "views/settingsmenu.gfx",
    "views/settings.gfx",
    "views/popup.gfx",
    "views/pausemenu.gfx",
    "views/exploreresults.gfx",
    "views/raceresults.gfx",
    "views/explorepostmenu.gfx",
];

/// The globe counts as zoomed out while its radius on the screen is under this (in screen heights).
/// One frame: the script and the movies, the stage, the UI's update and requests, the front end's audio, the logs.
pub(super) fn shell_step(mut shell: ResMut<Shell>, mut ui: ResMut<GameUiRes>, mut f: Frame) {
    let _lag = ssx_core::lag::part(|| "shell_step");
    let s = &mut *shell;
    // the window's close: the game's exit, as the menu's Exit
    if f.closes.read().count() > 0 {
        s.ask_exit(AppExit::Success, "the window's close");
    }
    // the renderer stopped (its device lost): the exit, after the writers, as any other
    if let Some(stopped) = f.render_stopped.as_ref().filter(|r| r.is_added()) {
        let why = if stopped.device_lost { "the graphics device was lost" } else { "the renderer stopped on an error" };
        s.ask_exit(AppExit::error(), why);
    }
    if let Some(end) = f.benchmark_end.as_ref().filter(|e| e.is_added()) {
        s.ask_exit(if end.ok { AppExit::Success } else { AppExit::error() }, "the benchmark scene's end");
    }
    s.exit_frame(&ui, f.display.as_deref_mut(), &mut f.exit_wait, &mut f.exit);
    if s.exit_written()
        && let Some(end) = f.render_stop_end.as_deref_mut()
        && !end.exit_written
    {
        end.exit_written = true;
    }
    // `SSX_SHELL_FRAME_SLEEP_MS`: a loaded machine's frame times without the load
    if let Some(ms) = s.frame_sleep {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
    for n in std::mem::take(&mut s.notes) {
        if n.contains("ERROR") {
            error!("{n}");
        } else {
            info!("{n}");
        }
    }
    // the globe's view of this frame; while a level is in the world its frame is drawn instead
    if f.ui_frame.viewport.y > 0 {
        let aspect = f.ui_frame.viewport.x as f32 / f.ui_frame.viewport.y as f32;
        let globe = match s.stage {
            Stage::Level => None,
            _ => ui.fe.as_ref().and_then(|fe| fe.globe_frame(aspect)),
        };
        f.globe.frame = globe;
    }
    // the display the movies are told (before the front end's first update: the UI starts with the window's)
    if let Some(window) = f.windows.iter().next()
        && let Some(scene) = f.scene.state()
    {
        let now = f.real.elapsed_secs_f64();
        super::display::display_class_frame(&mut s.display_pending, s.started, &mut ui, scene, window, now);
    }
    // (the menus' movies read ahead on threads: with the Enhanced Menus mod only)
    if !s.started
        && !s.startup_ahead
        && ssx_core::rider_showcase::enabled()
        && let Some(sc) = f.scene.state()
    {
        s.startup_ahead = true;
        sc.lib.parse_ahead(STARTUP_MOVIES.iter().map(|m| m.to_string()));
        sc.lib.make_ready(MENU_MOVIES);
    }
    let drawn = f.ready.0 && f.ui_frame.viewport.x > 0;
    s.ready_frames = if drawn { s.ready_frames + 1 } else { 0 };
    if !s.started {
        s.started = s.ready_frames >= 5;
        if !s.started {
            return;
        }
    }
    if s.hold > 0 {
        s.hold -= 1;
        if s.hold == 0 && !s.pending_shots.is_empty() {
            for name in std::mem::take(&mut s.pending_shots) {
                screenshot(&mut f.commands, s.shot_dir.join(format!("{name}.png")), false);
            }
            s.hold = 3;
        }
        return;
    }
    if let Some(n) = s.stats_in.as_mut() {
        *n = n.saturating_sub(1);
        if *n == 0 {
            s.stats_in = None;
            s.op_stats = true;
        }
    }
    let (dt, movie_dt) = frame_clocks(&f.time, &f.real);
    // the script runs on the front end's clock while no level is riding (and its presses wait no exit)
    if !f.level.as_ref().is_some_and(|l| l.takes_input()) && s.exiting.is_none() {
        let _lag = ssx_core::lag::part(|| "presses");
        let shots = s.host.frame(&mut ui, dt);
        if !shots.is_empty() {
            s.pending_shots = shots;
            s.hold = 2;
        }
        if !std::mem::take(&mut s.host.displays).is_empty() {
            warn!(
                "shell: --script display=…: the game's display follows its window (resize it or Alt+Enter); not taken"
            );
        }
        // the script's keys and test pad buttons (round modinput1): to the game's input at the next frame's start
        let inputs = std::mem::take(&mut s.host.inputs);
        #[cfg(feature = "scripts")]
        let inputs = match f.script_inputs.as_deref_mut() {
            Some(t) => t.take(inputs),
            None => inputs,
        };
        if !inputs.is_empty() {
            warn!("shell: --script down=… / up=…: {} steps not taken (no test input, or 256 wait)", inputs.len());
        }
    }
    if f.level.as_ref().is_some_and(|l| l.results_shown()) {
        s.next_segment();
    }
    // world (modworld1): single player's relaunch for a script's rider (`relaunch.rs`)
    #[cfg(feature = "scripts")]
    if f.live.is_none()
        && let Some(r) = f.relaunch.as_deref_mut()
    {
        s.relaunch_frame(&mut ui, f.level.as_deref(), r);
    }
    // a network session: its launch, its level's state, its end (`live.rs`)
    if let Some(live) = f.live.as_deref_mut()
        && s.live_frame(&mut ui, f.level.as_deref(), live)
    {
        f.commands.remove_resource::<crate::shell::live::LiveSession>();
        #[cfg(feature = "net")]
        (f.net.finished)(&mut f.commands);
    }
    // `--link`: once the Project Avalanche menu is idle and the first start's name prompt answered, the browser with the
    // link's server for the player's yes
    #[cfg(feature = "net")]
    if s.link.is_some()
        && ui.fe.as_ref().is_some_and(|fe| fe.ava.hub.active)
        && !ui.views_loading()
        && !ui.name_prompt_waiting()
        && let Some(address) = s.link.take()
    {
        info!("shell: the link's server {address}: the browser asks the player");
        ui.open_link(address);
        ui.nav.raise(ssx_ui::game::fe::ava::browser::OPEN);
    }
    // `--launch`: START, then the drop once the boot's background is
    // off and the menu's views are in (`game-shell.md` §5)
    if s.stage == Stage::Menus
        && let Some((name, at)) = s.test_launch.clone()
        && s.host.time >= at
    {
        let screen = ui.fe.as_ref().map(|fe| fe.screen);
        let menu = !ui.nav.is_active("backgroundcontainer_on") && screen != Some(ssx_ui::game::fe::screens::id::BOOT);
        if menu && !ui.views_loading() {
            s.test_launch = None;
            let session = std::mem::take(&mut s.session_launch);
            let key = ui.fe.as_ref().and_then(|fe| fe.career.event_named(&name)).map(|e| e.key);
            // `--launch-mode freeride`: the TU's Freeride on the drop (its event with the Freeride flag)
            let free = !session && s.test_map_mode.as_deref() == Some("freeride");
            match key {
                // the drop with the rider and items the globe's path to it equips (`flow::test_launch`: the tutorial
                // branch, the final drop's start, or the equipment screen's rider), then `ForceStartTrackMessage`. The
                // globe's focus is put on the drop first (`FEGlobeGoToNode` {drop, 2}): the menus this launch skips
                // leave it there, and the way back from an Explore drop (`evaluatePrevious` → the drop screen) shows
                // the drop in focus — without it the drop screen came back empty
                Some(key) => ui.fe_call(move |fe, env| {
                    ssx_ui::game::fe::progression::go_to_node(fe, key, 2);
                    // a network session's drop: its rider and loadout equipped before the commit (no tutorial drop
                    // reaches here: the join refuses them)
                    if session {
                        ssx_ui::game::fe::flow::launch_session(fe, env, key);
                    } else {
                        ssx_ui::game::fe::flow::test_launch(fe, env, key, free);
                    }
                }),
                None => error!("shell: --launch {name}: no such ui_drop"),
            }
        } else if s.host.time - at > LAUNCH_BOOT_WAIT {
            s.test_launch = None;
            error!(
                "shell: --launch {name}: the boot flow did not end within {LAUNCH_BOOT_WAIT} s (screen {screen:?}, the \
                 boot's background loaded {}, views still loading {:?}): not launched",
                ui.nav.is_active("backgroundcontainer_on"),
                ui.loading_view_names()
            );
        } else {
            s.boot_press(&mut ui, &format!("--launch {name}"));
        }
    }
    // maps (M8b): the Maps page's list, `--launch-map`
    s.maps_frame(&mut ui);
    // the packages' menus: what the player did in them
    s.mod_menus_frame(&mut ui);
    // a test launch's start: the name prompt from its launch on (it asks at the menu's next rest)
    #[cfg(feature = "net")]
    if s.name_prompt_after_launch && s.test_launch.is_none() && s.test_map.is_none() {
        s.name_prompt_after_launch = false;
        ui.arm_name_prompt();
    }
    // the viewport the frame is laid out in: the render resolution when it is not the window's own (the frame is scaled
    // to the window after)
    let window = f
        .render_scale
        .as_deref()
        .filter(|r| r.enabled)
        .map_or_else(|| f.windows.iter().next().map_or(Vec2::new(1280.0, 720.0), |w| w.size()), |r| r.size.as_vec2());
    s.play_movie(&mut ui, movie_dt, window, &mut f.images, &mut f.sprites, &mut f.cameras, f.audio.as_deref_mut());
    // the port's movie slot behind the globe: while the backdrop draws the background and no movie covers the frame
    let backdrop_shown = s.movie.is_none() && f.globe.frame.as_ref().is_some_and(|g| g.visible);
    // (held on its picture while the package whose movie plays there pauses it: its clock stands)
    let backdrop_dt = if f.globe.backdrop_paused { 0.0 } else { movie_dt };
    f.globe.backdrop_movie = s.backdrop.frame(backdrop_shown, backdrop_dt, &mut f.images);
    let source = f.globe.backdrop_movie.as_ref().and(s.backdrop.source());
    if f.globe.backdrop_source.as_deref() != source {
        f.globe.backdrop_source = source.map(str::to_string);
    }
    // the ghost saves' first state (0x82540F50): the kept runs' recording once the recorder halts, or as it stands
    // when the level is about to be left (the stage's teardown just below)
    if s.stage == Stage::Level
        && let (Some(l), Some(ride)) = (f.level.as_mut(), f.ride.as_deref())
    {
        let leaving = ui.fe.as_ref().is_some_and(|fe| !fe.in_drop);
        let gamertag = ui.values.str(0x22B).to_string(); // `USER_gamertag`
        for g in l.take_ghost(ride, &gamertag, leaving) {
            // the task's upload (bit 1) takes the deflated file (`GhostFile_Deflate` 0x82540F50), its local save (bit
            // 4) the ghosts file
            if g.upload || g.live {
                let file =
                    g.file.as_ref().and_then(|f| f.write().ok()).and_then(|b| ssx_formats::ghost::compress(&b).ok());
                // a Global Event's task (bit 2: 0x824292E0) hands it to the live event manager's upload
                if g.live {
                    ui.live_ghost_recording(file);
                } else if let Some(run) = ui.fe.as_mut().and_then(|fe| fe.results_run.as_mut()) {
                    run.recording(file);
                }
            }
            if g.keep {
                let kept = s.keep_ghost(g, &mut ui);
                if let Some(run) = ui.fe.as_mut().and_then(|fe| fe.results_run.as_mut()) {
                    run.local_saved(kept);
                }
            }
        }
    }
    // a restart's own ghost: the drop screen's request loaded from the ghosts file again, after the saves the restart
    // ended above (`game_level::OwnGhostReload`); the level holds its start for it
    if s.stage == Stage::Level
        && let Some(l) = f.level.as_mut()
        && let Some((drop, slot)) = l.own_ghost_reload_due()
        && let Some(replay) = s.own_slot_load(&mut ui, drop, slot)
    {
        l.own_ghost_reloaded(replay);
    }
    // a restart's friend's ghost whose last fetch gave none: fetched again (`game_level::OwnGhostReload::FriendDue`)
    if s.stage == Stage::Level
        && let Some(l) = f.level.as_mut()
        && let Some((drop, id)) = l.friend_ghost_fetch_due()
        && let Some(replay) = s.friend_fetch(&mut ui, drop, id)
    {
        l.own_ghost_reloaded(replay);
    }
    // a Global Event's leader's ghost the live event manager asked for (`game_level::live_ride`): the level's next
    // frame races it and pings
    if s.stage == Stage::Level
        && let Some(l) = f.level.as_mut()
        && let Some((drop, id)) = l.leader_ghost_fetch_due()
        && let Some(replay) = s.leader_fetch(&mut ui, drop, id)
    {
        l.leader_ghost_fetched(replay);
    }
    let was_loading = s.loading.is_some();
    s.stage_step(&mut ui, f.level.as_deref(), f.ride.as_deref(), f.live.as_deref_mut());
    // (`None` only after a panic in the UI's build, which went on in the system that joined it)
    let Some(sc) = f.scene.state() else { return };
    // a level's load started: the HUD's movies parsed beside it (`preload_hud`, in the frame its loaded data arrives,
    // takes them; its containers' views are asked for there)
    if !was_loading && s.loading.is_some() {
        sc.lib.parse_ahead([super::world::HUD_VIEW.to_string()]);
    }
    let t0 = Instant::now();
    if let Some(vm) = sc.vm.as_mut() {
        let _lag = ssx_core::lag::part(|| "ui.update");
        // (loads made ready on threads in the menus: with the Enhanced Menus mod only, else all at once as upstream)
        sc.lib.load_async = s.stage == Stage::Menus && ssx_core::rider_showcase::enabled();
        ui.update(vm, &mut sc.lib, &mut sc.player, dt);
    }
    // the UI draws nothing while the movie manager holds a movie (0x8237E650, 0x823F93F8), nor while the port's photo
    // camera is open over the pause (`game_level::photo`; its PORT(choice) is at `game_level::photo::Bounds::about`)
    sc.hidden = ui.fe.as_ref().is_some_and(|fe| fe.movie_queued() || fe.ava.photo.is_open());
    // the Project Avalanche intro over the boot, after the update (`intro.rs`)
    // (the viewport's pixels: the render resolution's, or the window's physical size)
    let pixels = f
        .render_scale
        .as_deref()
        .filter(|r| r.enabled)
        .map_or_else(|| f.windows.iter().next().map_or(window.as_uvec2(), |w| w.physical_size()), |r| r.size);
    let mut draw = super::intro::Draw {
        images: &mut f.images,
        sprites: &mut f.sprites,
        cameras: &mut f.cameras,
        window,
        pixels,
        picture: &mut f.intro_picture,
        limits: f.render_device.as_deref().map(|d| d.limits()),
    };
    s.intro.frame(&mut ui, movie_dt, &mut draw, f.audio.as_deref_mut());
    // the game's one fader, drawn after the UI (`ssx_bevy_ui::fade`)
    if let Some(fe) = ui.fe.as_ref() {
        f.fade.set(fe.screen_fade());
    }
    let fe_time = ui.fe.as_ref().map_or(0.0, |fe| fe.time);
    s.fade_shot(&mut f.commands, f.fade.alpha, fe_time);
    if let Some(l) = f.level.as_mut() {
        l.ui_cpu(t0.elapsed() + sc.last_cpu);
    }
    // `--autoplay`: a tutorial popup three A presses did not close is reported once
    let presses = f.level.as_ref().map_or(0, |l| l.popup_presses());
    if presses >= 3 && !std::mem::replace(&mut s.popup_reported, true) {
        report_popup(sc);
        screenshot(&mut f.commands, s.shot_dir.join("popup_not_closed.png"), false);
    } else if presses == 0 {
        s.popup_reported = false;
    }
    // the settings' commit, restart / quit the level's; Exit asked (it ends the app once the writers are done:
    // `exit.rs`); an Exit the script's host took (`Host::exit_asked`) the same
    let mut requests = ui.take_requests();
    if std::mem::take(&mut s.host.exit_asked) {
        requests.push(ssx_ui::game::fe::pause::GameRequest::ExitGame);
    }
    for r in requests {
        use ssx_ui::game::fe::pause::GameRequest;
        info!("shell: game request {r:?}");
        match (r, f.level.as_mut()) {
            (GameRequest::ExitGame, _) => s.ask_exit(AppExit::Success, "the menu's Exit"),
            (GameRequest::SaveSettings, _) => {
                // the settings' commit (0x825C51A8): the front-end chunk, before the FE manager's save writes it
                s.save.front_end_from(&ui.values);
                s.notes.push("shell: the audio settings applied".into());
                s.op_audio = true;
            }
            (r, Some(l)) => l.request(r),
            _ => {}
        }
    }
    // the server browser's joins and their cancel (the `net` feature's session)
    #[cfg(feature = "net")]
    for r in ui.take_net_requests() {
        info!("shell: the browser asks {r:?}");
        if f.live.is_some() && matches!(r, ssx_ui::game::fe::ava::browser::NetRequest::Connect(_)) {
            let reason = Some("a network session is already running".to_string());
            ui.net_progress(ssx_ui::game::fe::ava::browser::NetProgress::Ended { reason, refusal: None });
            continue;
        }
        (f.net.request)(&mut f.commands, r);
    }
    // the lead profile's load flow (`fe::saveload`)
    let asked = ui.fe.as_mut().map(|fe| std::mem::take(&mut fe.saveload.requests)).unwrap_or_default();
    for r in asked {
        use ssx_ui::game::fe::saveload::{self, GhostsLoad, LoadError, Request};
        info!("shell: save library request {r:?}");
        match r {
            Request::Load => {
                if let Some(profile) = s.save.retry() {
                    s.op_audio |= s.save.profile_into(&mut ui, profile, &s.big_root).is_some();
                }
                let error = s.save.damaged.then_some(LoadError::Corrupt);
                ui.fe_call(|fe, env| saveload::loaded(fe, env, error));
            }
            // (the load flow's save writes the new profile: `savemgr`)
            Request::SaveNew => s.save.replace_damaged(),
            Request::NoSaving => s.ghosts.not_loaded(),
            Request::LoadGhosts(load) => {
                let read = s.ghosts.reread(&s.save.schema, load == GhostsLoad::SignIn);
                info!("shell: the ghosts file read again: {read:?}");
                if load == GhostsLoad::SignIn {
                    ui.fe_call(|fe, env| saveload::ghosts_loaded(fe, env, read));
                }
            }
            Request::NewGhosts => s.new_ghosts(),
            Request::NoOwnGhost => s.own_ghost_cancelled = true,
        }
    }
    // the marks of the ride's openers that started playing: into the profile's state of mod content (its next save
    // keeps them) and written beside the save at once, alone (round modopener1, `content.md` §16.16)
    if let Some(fe) = ui.fe.as_mut() {
        let started = ssx_audio::musicbox::opener::take_started();
        if !started.is_empty() {
            for l in ssx_bevy_audio::music::opener::mark_profile(&mut fe.profile.mod_state, &started) {
                fe.note(l);
            }
            if let Some(l) = s.save.write_marks(&started, fe.savemgr.no_saving) {
                fe.note(l);
            }
        }
    }
    // the achievements record beside the save, written when the front end's changed: an unlock, the RiderNet account's
    // merge (round rnachieve1)
    if let Some(fe) = ui.fe.as_mut() {
        s.save.write_achievements(fe);
    }
    // the results' save (0x8251D858 → 0x8251BC50 {user, mode 1})
    if f.level.as_mut().is_some_and(|l| l.take_save()) {
        ui.fe_call(|fe, env| ssx_ui::game::fe::savemgr::request(fe, env, ssx_ui::game::fe::savemgr::SaveEnd::Results));
    }
    // the save library's device: the write it asked for this frame, the end of the one under way
    s.device_frame(&mut ui, f.audio.as_deref(), f.ride.as_deref());
    // the "Saving" icon while the exit waits for the writers
    s.update_save_icon(&mut ui);
    // the UI sounds of this frame (message 0xA80A89B7) on the plugged engine (`audio.md` §15.3)
    let sounds = ui.take_ui_sounds();
    // the FE audio object's posts (0x82510F20, message 0x9E733298) to the audio service's receiver
    let posts = ui.take_ui_posts();
    let messages = ui.take_fe_messages();
    // the music menu's requests: the preview (`PlaySong` 0x830A37B8) and its stop (0x83085D78)
    let music_requests = ui.fe.as_mut().map(|fe| std::mem::take(&mut fe.music.requests)).unwrap_or_default();
    if let Some(audio) = f.audio.as_mut() {
        use ssx_ui::game::fe::music::MusicRequest;
        for r in music_requests {
            match r {
                MusicRequest::Preview { id, key } => audio.preview(&s.big_root, id, key.as_ref()),
                MusicRequest::StopPreview => audio.stop_preview(),
            }
        }
        // a level's load from the front end: no menu post (the game info's +0x307, 0x8308ABA8)
        audio.set_level_loading(s.loading.is_some());
        if let Some(fe) = ui.fe.as_mut() {
            fe.music.controller_playing = audio.preview_playing();
            // the controller's 0x830AAA16 on each `NewMusicSelection` (0x830A6380) for the activity manager's
            // now-playing timer, and the music service's song information it asks for (0x830A1948)
            fe.notifications.music_selections(ssx_audio::musicbox::selections());
            fe.notifications.song = ssx_audio::musicbox::now_playing();
            // the menu's switches into the menu posts' MusicBox (0x830A60C8)
            if fe.music.take_switches_changed() {
                audio.set_song_switches(&fe.music.switches());
            }
        }
    }
    if let Some(audio) = f.audio.as_mut() {
        let boost = ui.values.float(ssx_ui::game::values::id::BOOST_PERCENT);
        for id in sounds {
            audio.ui_sfx(id, boost);
        }
        // the audio service's clock (its stopwatch 0x83912160): the host's
        let now_ms = s.host.time * 1000.0;
        for p in posts {
            audio.ui_post(p.id, p.delay_ms, now_ms);
        }
        use ssx_ui::game::fe::FeMessage;
        for m in messages {
            match m {
                FeMessage::HintShown(kind) => audio.hint_shown(kind),
                FeMessage::HintClosed => audio.hint_closed(),
                FeMessage::PopupState(v) => audio.popup_state(v),
                FeMessage::PauseMenuAudio { opened, leaving, closed } => {
                    audio.pause_menu_event(opened, leaving, closed)
                }
                FeMessage::BootFlowLoaded => audio.boot_flow_loaded(),
                FeMessage::LoadoutRefresh => audio.launch_requested(),
            }
        }
    }
    // the race flow's state message every frame
    if let (Some(audio), Some(fe)) = (f.audio.as_mut(), ui.fe.as_ref()) {
        let kind = s.launch.as_ref().map_or(1, |l| ssx_audio::sfx_game::event_kind(l.event_type as u32));
        let nis = f.ride.as_deref().map_or(0, game_level::nis_state);
        // UI value 0x67 (0x823672F8 on the store 0x838AB660)
        audio.set_setting_67(ui.values.bool(0x67));
        // the Project Avalanche intro holds the music until its start (`ssx_ui::game::fe::ava::intro`)
        if fe.ava.intro.holds_music() {
            audio.intro_holds_music();
        }
        #[cfg(feature = "scripts")]
        audio.starting(
            fe.ava.intro.holds_music()
                || (fe.ava.intro.on
                    && fe.ava.intro.phase() == ssx_ui::game::fe::ava::intro::Phase::Waiting
                    && fe.frame_state == ssx_ui::game::fe::frame_state::FrameState::Startup),
        );
        audio.frame(fe.screen, kind, ui.values.bool(0x30), nis, ui.fe_audio_wind(), s.host.time * 1000.0);
        // the flow's UI-value watchers (0x82511AB8, message 0xC9044B23)
        audio.watch_ui(|id| ui.values.bool(id));
        // `RESULT_ScreenDataReadyForPublish` (0x1ED), `RESULT_GOAL_IsComplete` (0x1D7)
        audio.results(ui.values.bool(0x1ED), ui.values.bool(0x1D7));
    }
    // the state message back to the FE audio object (its +0x10 / +0x14) and the audio service's beat message
    if let Some(audio) = f.audio.as_ref() {
        let msg = audio.state();
        let beat = audio.beat().map(|b| ssx_ui::game::fe::globe::audio::Beat {
            beat: b.beat,
            to_beat: b.to_beat,
            bar: b.bar,
            to_bar: b.to_bar,
        });
        ui.fe_audio_message(msg.screen, msg.state, beat);
    }
    let presses = s.host.log[s.log_seen.1.min(s.host.log.len())..].iter().filter(|l| l.contains("host: press")).count();
    if presses > 0 && s.input_log {
        s.notes.push(format!(
            "shell: input at {:.2} s: views loading {:?}; nav {:?}; {}",
            s.host.time,
            ui.loading_view_names(),
            ui.nav.active_leaves(),
            input_report(sc)
        ));
    }
    s.print_logs(&ui);
    // the scripted run's end: the FE seconds, or the levels played and the front end back — or the last level's
    // results up with nothing left that leaves them or is taken under them (no press due, no `|` segment, no ride
    // shot, no network round's level script; `--follow-prompts` presses through them): `--autoplay` rides only, the
    // results wait for a press (`game-shell.md` §7)
    let t = s.host.time;
    let results_held = s.max_rides.is_some_and(|n| s.rides >= n)
        && s.stage == Stage::Level
        && !s.follow_prompts
        && s.segment_started
        && s.segments.is_empty()
        && s.host.script.is_empty()
        // (and the results' ghost save, which waits for the recorder's stop 3 s on, has its recording)
        && f.level.as_ref().is_some_and(|l| l.results_shown() && l.test_run_done() && !l.ghost_pending());
    if results_held && s.done_at.is_none() {
        info!("shell: level {}'s results are up and nothing scripted leaves them: the run ends", s.rides);
    }
    let rides_over = s.max_rides.is_some_and(|n| s.rides_done >= n) && s.stage == Stage::Menus || results_held;
    if s.exiting.is_some() {
        // the exit waits for the writers
    } else if !rides_over && !s.seconds.is_some_and(|x| t >= x) {
        // the results' last press restarts the level in place (three UI frames on): the results went, the run goes on
        s.done_at = None;
    } else {
        let at = *s.done_at.get_or_insert(t);
        let pending = s.host.script.first().is_some_and(|(due, _)| *due <= at + 5.0);
        if (t - at >= 2.0 && !pending) || t - at >= 5.0 || s.seconds.is_some_and(|x| t >= x) {
            info!("shell: the scripted run ends at {t:.2} s (levels played {})", s.rides_done);
            let check = &*f.world_check;
            if check.covered.is_empty() {
                s.ask_exit(AppExit::Success, "the scripted run's end");
            } else {
                error!(
                    "world check: the level's world was covered in {} of {} ride screenshots: {}",
                    check.covered.len(),
                    check.shots,
                    check.covered.join(", ")
                );
                s.ask_exit(AppExit::error(), "the scripted run's end");
            }
        }
    }
}

/// The movies' input manager and the views in the layers for the log (`SSX_SHELL_INPUT_LOG=1`).
fn input_report(sc: &mut ssx_bevy_ui::UiSceneState) -> String {
    const VIEW: &str = "_level0.instance1.mc10.mView";
    let Some(vm) = sc.vm.as_mut() else { return String::new() };
    let mut cx = vm.ctx(&mut sc.lib, &mut sc.player);
    let text = |cx: &mut ssx_gfx::avm1::Ctx, path: &str| {
        let v = ssx_ui::game::resolve_path(cx, path);
        v.and_then(|v| cx.to_string(&v).ok()).map_or_else(|| "?".to_string(), |s| s.to_string())
    };
    let input = format!("{VIEW}.mInputManager");
    let mut out = Vec::new();
    for m in ["mMinPriority", "mInputLockManager.mLockCount", "mInputLockManager.mAllInputLocked"] {
        out.push(format!("{m} = {}", text(&mut cx, &format!("{input}.{m}"))));
    }
    if let Some(locks) = ssx_ui::game::resolve_path(&mut cx, &format!("{input}.mInputLockManager.mLocks")) {
        let labels: Vec<String> = cx.enumerate(&locks).iter().map(|k| k.to_string()).collect();
        out.push(format!("locks {labels:?}"));
    }
    let n = text(&mut cx, &format!("{input}.mListenerLists.length")).parse::<usize>().unwrap_or(0);
    for i in 0..n.min(32) {
        let at = format!("{input}.mListenerLists.{i}");
        let (priority, who) = (text(&mut cx, &format!("{at}.priority")), text(&mut cx, &format!("{at}.listener")));
        out.push(format!("listener {i}: priority {priority} {who}"));
    }
    if let Some(root) = ssx_ui::game::resolve_path(&mut cx, VIEW) {
        let layers: Vec<String> =
            cx.enumerate(&root).iter().map(|k| k.to_string()).filter(|k| k.starts_with("ssx_")).collect();
        for layer in layers {
            let Some(clip) = ssx_ui::game::resolve_path(&mut cx, &format!("{VIEW}.{layer}")) else { continue };
            let views: Vec<String> = cx.enumerate(&clip).iter().map(|k| k.to_string()).collect();
            if !views.is_empty() {
                out.push(format!("{layer}: {views:?}"));
            }
        }
    }
    out.join("; ")
}

/// The tutorial popup's view state for the log (`--autoplay`'s check).
fn report_popup(sc: &mut ssx_bevy_ui::UiSceneState) {
    const VIEW: &str = "_level0.instance1.mc10.mView.ssx_tutorial.tutorialpausemenu.mView.mcTutorialPopup";
    let Some(vm) = sc.vm.as_mut() else { return };
    let mut traces: Vec<String> =
        vm.trace_log.iter().rev().filter(|l| l.contains("Tutorial_Popup")).take(6).cloned().collect();
    traces.reverse();
    let mut cx = vm.ctx(&mut sc.lib, &mut sc.player);
    let mut state = Vec::new();
    let members = [
        "mIsPopupEnabled",
        "mIsPopupVisible",
        "mHasAnimatedIn",
        "_visible",
        "mcUnblurred._currentframe",
        "mcUnblurred._totalframes",
        "mcUnblurred._visible",
    ];
    for m in members {
        let v = ssx_ui::game::resolve_path(&mut cx, &format!("{VIEW}.{m}"));
        let text = v.and_then(|v| cx.to_string(&v).ok()).map_or_else(|| "?".to_string(), |s| s.to_string());
        state.push(format!("{m} = {text}"));
    }
    const INPUT: &str = "_level0.instance1.mc10.mView.mInputManager";
    let text = |cx: &mut ssx_gfx::avm1::Ctx, path: &str| {
        let v = ssx_ui::game::resolve_path(cx, path);
        v.and_then(|v| cx.to_string(&v).ok()).map_or_else(|| "?".to_string(), |s| s.to_string())
    };
    let mut input = Vec::new();
    for m in ["mMinPriority", "mInputLockManager.mLockCount", "mInputLockManager.mAllInputLocked"] {
        input.push(format!("{m} = {}", text(&mut cx, &format!("{INPUT}.{m}"))));
    }
    if let Some(locks) = ssx_ui::game::resolve_path(&mut cx, &format!("{INPUT}.mInputLockManager.mLocks")) {
        let labels: Vec<String> = cx.enumerate(&locks).iter().map(|k| k.to_string()).collect();
        input.push(format!("locks {labels:?}"));
    }
    let n = text(&mut cx, &format!("{INPUT}.mListenerLists.length")).parse::<usize>().unwrap_or(0);
    for i in 0..n.min(32) {
        let at = format!("{INPUT}.mListenerLists.{i}");
        let (priority, who) = (text(&mut cx, &format!("{at}.priority")), text(&mut cx, &format!("{at}.listener")));
        input.push(format!("listener {i}: priority {priority} {who}"));
    }
    // the popup's list (A is its `OnAdvance`)
    let list_path = format!("{VIEW}.mcUnblurred.mcCallout.mcListAnim.mcList");
    let mut list = Vec::new();
    if let Some(l) = ssx_ui::game::resolve_path(&mut cx, &list_path) {
        let names: Vec<String> = cx.enumerate(&l).iter().map(|k| k.to_string()).collect();
        for n in names.iter().filter(|n| n.starts_with('m') && !n.starts_with("mc")).take(40) {
            list.push(format!("{n} = {}", text(&mut cx, &format!("{list_path}.{n}"))));
        }
    }
    error!(
        "shell: the tutorial popup did not close on A (autoplay, 3 presses): {}; its last traces: {traces:?}; the \
         input manager: {}; the list: {}",
        state.join(", "),
        input.join("; "),
        list.join(", ")
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_ui::game::fe::ava::keyboard::{LineKey as L, TextInput as T};

    #[test]
    fn keys_become_text() {
        assert_eq!(key_text(KeyCode::KeyA, Some("a"), false), [T::Char('a')]);
        assert_eq!(key_text(KeyCode::KeyA, Some("A"), false), [T::Char('A')]);
        assert_eq!(key_text(KeyCode::Backspace, Some("\u{8}"), false), [T::Backspace]);
        assert_eq!(key_text(KeyCode::Enter, Some("\r"), false), [T::Enter]);
        assert_eq!(key_text(KeyCode::Tab, Some("\t"), false), [T::Line(L::Next)]);
        assert_eq!(key_text(KeyCode::ArrowUp, None, false), [T::Line(L::Up)]);
        assert_eq!(key_text(KeyCode::ShiftLeft, None, false), []);
        assert_eq!(key_text(KeyCode::Digit2, Some("\u{e9}"), false), [T::Char('\u{e9}')]);
    }

    /// A frame of 0.8 s (a software renderer's): 0.1 s of the front end's clock, all 0.8 s of the movies' — they had
    /// the front end's, and a 3.7 s movie took 26.7 s at 1.2 frames a second.
    #[test]
    fn a_slow_frame_counts_in_full_for_the_movies() {
        let mut time = Time::<()>::default();
        let mut real = Time::<Real>::default();
        // the real clock's first update only starts it
        real.update_with_duration(std::time::Duration::ZERO);
        for ms in [16, 800, 33] {
            let d = std::time::Duration::from_millis(ms);
            time.advance_by(d);
            real.update_with_duration(d);
            let (fe, movie) = frame_clocks(&time, &real);
            assert_eq!(fe, (ms as f64 / 1000.0).min(0.1));
            assert_eq!(movie, ms as f64 / 1000.0);
        }
    }
}
