// PORT(choice): when a spectator's keys reach the camera (`ssx_bevy_world::camera::spectator`): not while the player
// writes in the chat or holds its quick lines, not under a menu's capture, the pause or the results. The retail game
// has no spectator.

use bevy::prelude::*;
use ssx_bevy_ui::GameUiRes;
use ssx_bevy_world::camera::spectator::{Spectator, View};
use ssx_ui::game::GameUi;
use ssx_ui::game::fe::ava::session::standings::{Entry, Pick};
use ssx_ui::game::fe::ava::session::viewing::{Camera, Guide, Measure};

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

// PORT(choice): a spectator can hide the whole UI (H, or the right stick's click) for a clear picture. What needs the
// player shows all the same: a menu, the results, a popup, the chat while it is written in.
pub(super) fn hides_ui(spectator: &Spectator, ui: &ssx_ui::game::GameUi) -> bool {
    spectator.ui_hidden
        && spectator.controls
        && !spectator.list
        && !ui.values.bool(ssx_ui::game::fe::pause::POPUP_IS_ACTIVE)
}

/// The bar's controls: the camera's in use, for the device last used.
pub fn guide(spectator: &Spectator) -> Guide {
    let camera = match spectator.view {
        View::Follow => Camera::Follow,
        View::Rotate => Camera::Rotate,
        View::Free => Camera::Free,
    };
    Guide { camera, pad: spectator.pad, ghost: spectator.ghost.map(|p| p.paused), list: spectator.list }
}

/// What the spectator's list shows.
pub struct Listed {
    /// None where no runs are recorded.
    pub top: Option<Vec<Entry>>,
    pub players: Vec<Entry>,
    pub measure: Measure,
    pub watched: Option<Pick>,
}

/// The list while it is open, filled again each frame by `rows`; what the player chose in it.
pub fn list(spectator: &mut Spectator, ui: &mut GameUi, rows: impl FnOnce(&mut GameUi) -> Listed) -> Option<Pick> {
    let rows = spectator.list.then(|| rows(ui));
    let shown = &mut ui.fe.as_mut()?.ava.session.standings;
    let Some(rows) = rows else {
        *shown = None;
        return None;
    };
    let s = shown.get_or_insert_default();
    s.fill(rows.top, rows.players, rows.measure.label(), rows.watched);
    let (step, choice) = spectator.take_list();
    s.step(step);
    let pick = s.focused().filter(|_| choice)?;
    *shown = None;
    spectator.picked();
    Some(pick)
}
