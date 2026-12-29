// PORT(choice): when a spectator's keys reach the camera (`ssx_bevy_world::camera::spectator`): not while the player
// writes in the chat or holds its quick lines, not under a menu's capture, the pause or the results. The retail game
// has no spectator.

use bevy::prelude::*;
use ssx_bevy_ui::GameUiRes;
use ssx_bevy_world::camera::spectator::{Spectator, View};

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

/// The spectator's controls, with the camera in use beside the camera's key.
pub fn lines(ui: &mut GameUiRes, view: View) -> String {
    let (name, hint) = match view {
        View::Follow => ("TXT_AVA_SPECTATE_FOLLOW", "TXT_AVA_SPECTATE_HINT_FOLLOW"),
        View::Rotate => ("TXT_AVA_SPECTATE_ROTATE", "TXT_AVA_SPECTATE_HINT_ROTATE"),
        View::Free => ("TXT_AVA_SPECTATE_FREE", "TXT_AVA_SPECTATE_HINT_FREE"),
    };
    let camera = ui.0.loc.text(name);
    ui.0.loc.format(hint, &[&camera])
}
