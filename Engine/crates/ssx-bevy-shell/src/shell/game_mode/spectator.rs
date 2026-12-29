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
}

/// The bar's controls: the camera's in use, for the device last used.
pub fn guide(spectator: &Spectator) -> Guide {
    let camera = match spectator.view {
        View::Follow => Camera::Follow,
        View::Rotate => Camera::Rotate,
        View::Free => Camera::Free,
    };
    Guide { camera, pad: spectator.pad }
}
