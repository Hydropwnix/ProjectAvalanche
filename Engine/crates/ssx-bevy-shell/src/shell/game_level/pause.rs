//! The game's pause manager stepped at a game frame's start
//! (`Docs/architecture/game-shell.md` §2, `frontend.md` §16.1).

use bevy::prelude::*;
use ssx_ui::game::GameUi;

use super::LevelGame;
use crate::shell::game_mode::GameUiRes;
use ssx_bevy_audio::music::frontend::FrontEndAudio;
use ssx_bevy_world::ride::Ride;

/// The start of a game frame (`FSGameSimulationBE_Step` 0x823D2DF0): the pause manager's update (0x82373B68), then the
/// pause's begin (0x823D2590) or end (0x823D2D40) on a change (`game-shell.md` §2, `frontend.md` §16.1).
pub(super) fn pause_now(l: &mut LevelGame, ride: &mut Ride, ui: &mut GameUi, audio: Option<&mut FrontEndAudio>) {
    let Some(fe) = ui.fe.as_mut() else { return };
    let edge = fe.pause_step();
    // then the loop's step for this frame (`LoopSimulation`'s stage 0x8236EA70 reads the pause manager's bytes the
    // update just wrote): its fixed delta, times the factor +0xD8 unless paused without reason 2
    ride.session.set_loop_step(fe.game_pause.holds_without_reason_2());
    let Some(paused) = edge else { return };
    let sound = fe.game_pause.audio_event();
    let event_mode = fe.game_mode == 3;
    l.paused = paused;
    // PORT(choice): a Global Event's watcher has no ride to hold, and what it watches goes on: its camera stays with the
    // rider under the pause menu, in the view it is in. The pause ends as it began, whatever the player chose in it. The
    // console's pause holds every player's ride, and it has no watcher.
    if paused {
        l.runs_on = l.live || (event_mode && ui.live_events.watch.on);
    }
    // the pause's begin and end both call 0x823833E8 (0x823D25E8 / 0x823D2DA0): in game mode 3 (`FUN_825775C0`) the
    // live-event manager's 0x82422640 (+0x401 set) or 0x824226D0 (cleared); not for a watcher
    if event_mode && (l.live || !l.runs_on) {
        if paused {
            ui.live_events.pause();
        } else {
            ui.live_events.resume();
        }
    }
    if l.runs_on {
        // a network session, or a Global Event's watcher: the ride steps on with its pads released, the music's pause
        // event is not sent
        // Docs/architecture/multiplayer.md §6.4
        // TODO(guess): a port choice — the game's pause holds the simulation (0x823D2590, only the score manager's
        // update runs; `Session::pause_begin`), and the original's pause in its online sessions (the live events) is
        // not decoded; a network session cannot hold the others' ride; settle: the live events' pause, if it is ever
        // decoded (the live-event manager 0x82426C18).
        ride.hold_pads(paused);
        // the pause's end: the HUD takes what the steps under it wrote (`step::feed_step`)
        if !paused && let Some(hold) = l.sim_hold.take() {
            hold.release(ui);
        }
    } else if paused {
        ride.pause();
    } else {
        ride.resume();
    }
    if let Some(a) = audio.filter(|_| !l.runs_on && (!paused || sound.is_some())) {
        // the music pauses unless it is a tutorial popup's pause (0x830A1580)
        a.game_pause_event(paused, sound == Some(true));
    }
    info!(
        "level: the game {} at ride time {:.2} s, UI frame {}{}",
        if paused { "pauses" } else { "runs again" },
        ride.seconds(),
        l.ui_frames,
        if sound == Some(true) { " (a tutorial popup)" } else { "" }
    );
}

/// [`pause_now`] at a frame's start (`PreUpdate`, after the shell's world changes).
pub fn pause_frame(
    level: Option<ResMut<LevelGame>>,
    ride: Option<ResMut<Ride>>,
    mut ui: ResMut<GameUiRes>,
    mut audio: Option<ResMut<FrontEndAudio>>,
) {
    let by_ride = match (level, ride) {
        (Some(mut level), Some(mut ride)) => {
            pause_now(&mut level, &mut ride, &mut ui.0, audio.as_deref_mut());
            level.up && !ride.hold && !level.paused
        }
        _ => {
            _ = ui.0.fe.as_mut().and_then(|fe| fe.pause_step());
            false
        }
    };
    // the screen fader keeps the ride's clock while the ride runs ([`feed_step`]), else the FE update steps it
    if let Some(fe) = ui.0.fe.as_mut() {
        fe.fader_by_ride = by_ride;
    }
}
