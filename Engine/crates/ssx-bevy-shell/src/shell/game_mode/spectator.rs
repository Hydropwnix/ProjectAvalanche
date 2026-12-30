// PORT(choice): when a spectator's keys reach the camera (`ssx_bevy_world::camera::spectator`): not while the player
// writes in the chat or holds its quick lines, not under a menu's capture, the pause or the results. The retail game
// has no spectator.

use bevy::prelude::*;
use ssx_bevy_ui::GameUiRes;
use ssx_bevy_world::camera::spectator::{Spectator, View};
use ssx_ui::game::fe::ava::session::viewing::{Camera, Guide};

use crate::shell::game_level::LevelGame;

pub(super) fn controls(
    mut spectator: ResMut<Spectator>,
    ui: Res<GameUiRes>,
    level: Option<Res<LevelGame>>,
    capture: Option<Res<super::MenuCapture>>,
) {
    let on = spectator.active()
        && level.is_some_and(|l| l.takes_input())
        && !ui.text_focused()
        && !ui.chat_held()
        && !capture.is_some_and(|c| c.held())
        && !ui.fe.as_ref().is_some_and(|fe| fe.game_pause.paused);
    if spectator.controls != on {
        spectator.controls = on;
    }
    // (the pause menu brings a hidden UI back for good: a way back for a player who forgot the key)
    if spectator.ui_hidden && ui.fe.as_ref().is_some_and(|fe| fe.game_pause.paused) {
        spectator.ui_hidden = false;
    }
}

// PORT(choice): a spectator can hide the whole UI (H, or the pad's View button) for a clear picture. What needs the
// player shows all the same: a menu, the results, a popup, the chat while it is written in.
pub(super) fn hides_ui(spectator: &Spectator, ui: &ssx_ui::game::GameUi) -> bool {
    spectator.ui_hidden && spectator.controls && !ui.values.bool(ssx_ui::game::fe::pause::POPUP_IS_ACTIVE)
}

/// The bar's controls: the camera's in use, for the device last used.
pub fn guide(spectator: &Spectator) -> Guide {
    let camera = match spectator.view {
        View::Follow => Camera::Follow,
        View::Rotate => Camera::Rotate,
        View::Free => Camera::Free,
    };
    Guide { camera, pad: spectator.pad, ghost: spectator.ghost.map(|p| p.paused) }
}
