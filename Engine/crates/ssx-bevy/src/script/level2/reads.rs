mod front_end;
mod hud;
#[cfg(test)]
mod tests;

use bevy::ecs::system::SystemParam;
use bevy::input::gamepad::{Gamepad, GamepadButton};
use bevy::prelude::*;
use ssx_script::host::game::GameFrame;
use ssx_script::host::game::reads::PadAxes;
use ssx_ui::game::GameUi;

use super::Level2;
use crate::script::ScriptBridge;
use crate::shell::game_mode::GameUiRes;

#[derive(Default)]
pub(in crate::script) struct Reads {
    front_end: front_end::FrontEndRead,
    hud: hud::HudRead,
    pad_axes: Option<PadAxes>,
}

impl Reads {
    pub(super) fn fill(&self, f: &mut GameFrame) {
        f.front_end = self.front_end.view();
        f.hud = self.hud.view();
        f.pad_axes = self.pad_axes;
    }
}

#[derive(SystemParam)]
pub(in crate::script) struct Observed<'w, 's> {
    ui: ResMut<'w, GameUiRes>,
    pads: Query<'w, 's, (Entity, &'static Gamepad)>,
    level: Option<Res<'w, crate::shell::game_level::LevelGame>>,
    ride: Option<Res<'w, crate::ride::Ride>>,
    bridge: Res<'w, ScriptBridge>,
}

pub(in crate::script) fn observe(mut l2: ResMut<Level2>, mut o: Observed) {
    let l2 = &mut *l2;
    if l2.api < 2 {
        l2.reads = Reads::default();
        return;
    }
    let ui = &mut o.ui.0;
    let front_end = o.level.is_none() && o.ride.is_none();
    l2.reads.pad_axes = pad_axes(ui, front_end, l2.ui.last_pad(), &o.pads);
    let disc = l2.profile.disc().filter(|_| front_end);
    l2.reads.front_end.observe(ui, disc.as_deref(), &o.bridge.content);
    l2.reads.hud.observe(ui);
}

fn pad_axes(ui: &GameUi, front_end: bool, last: Option<Entity>, pads: &Query<(Entity, &Gamepad)>) -> Option<PadAxes> {
    let fe = ui.fe.as_ref()?;
    if !front_end || fe.pads.system_ui || ui.text_focused() || fe.screen == ssx_ui::game::fe::screens::id::HUD {
        return None;
    }
    let (_, pad) = last.and_then(|e| pads.get(e).ok()).or_else(|| pads.iter().next())?;
    Some(axes_of(pad))
}

fn axes_of(pad: &Gamepad) -> PadAxes {
    let (l, r) = (pad.left_stick(), pad.right_stick());
    let t = |b: GamepadButton| pad.get(b).unwrap_or(0.0);
    PadAxes::checked([l.x, l.y], [r.x, r.y], [t(GamepadButton::LeftTrigger2), t(GamepadButton::RightTrigger2)])
}
