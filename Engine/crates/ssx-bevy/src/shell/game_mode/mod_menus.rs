use anyhow::{Result, bail};
use bevy::prelude::{info, warn};
use ssx_ui::game::GameUi;
use ssx_ui::game::fe::ava::mods::{Event, sample};

use super::Shell;

pub(super) fn install_sample(ui: &mut GameUi) -> Result<()> {
    let refused = ui.set_mod_menus(vec![sample::settings(), sample::player()]);
    if let Some(r) = refused.first() {
        bail!("--mod-menu-sample: the sample menu is refused: {r}");
    }
    info!("mods: the sample menus installed (--mod-menu-sample)");
    Ok(())
}

impl Shell {
    pub(super) fn mod_menus_frame(&mut self, ui: &mut GameUi) {
        if !self.mod_menu_sample {
            return;
        }
        for e in ui.take_mod_menu_events_of(&sample::PACKAGES) {
            info!("mods: {}", ssx_core::text::Text::new(format!("{e:?}")));
            let mut answer = Ok(());
            ui.fe_call(|fe, _| answer = sample::apply(fe, &e));
            if let Err(r) = answer {
                warn!("mods: the sample's answer to {} is refused: {r}", event_name(&e));
            }
        }
    }
}

fn event_name(e: &Event) -> &'static str {
    match e {
        Event::Opened { .. } => "an open",
        Event::Closed { .. } => "a close",
        Event::Edit { .. } => "an edit",
        Event::RowInput { .. } => "a row's input",
    }
}
