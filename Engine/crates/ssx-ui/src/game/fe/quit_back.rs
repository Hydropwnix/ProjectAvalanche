use super::flow::{self, DropScreen};
use super::screens::id;
use super::{FeEnv, FrontEnd};

pub const ENABLE: &str = "ava_quitback_enable";
pub const DISABLE: &str = "ava_quitback_disable";
const BACK_SOUND: i32 = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QuitBack {
    pub open: Option<(DropScreen, u32)>,
    pub shown: bool,
}

impl QuitBack {
    pub fn screen_changes(&mut self, screen: u32) {
        if screen != id::QUIT_STAGE {
            self.open = None;
        }
    }
}

pub fn open(fe: &mut FrontEnd, drop: u32) {
    let screen = if fe.game_mode == 3 { DropScreen::GlobalEvents } else { DropScreen::Explore };
    fe.quit_back.open = Some((screen, drop));
    fe.note(format!(
        "the quit's return asked for no screen: B / BACK goes to screen {:#x} with {drop:#010x}",
        screen.id()
    ));
}

pub fn listens(fe: &FrontEnd) -> bool {
    fe.quit_back.open.is_some() && fe.screen == id::QUIT_STAGE && fe.popups.stack.is_empty()
}

pub fn back(fe: &mut FrontEnd, env: &mut FeEnv) {
    if !listens(fe) {
        return;
    }
    let Some((screen, drop)) = fe.quit_back.open.take() else { return };
    fe.play_sound(BACK_SOUND);
    hide(fe, env);
    fe.note(format!("the quit's loading screen: B → message 0x8983A20F {{{:#x}, {drop:#010x}}}", screen.id()));
    flow::drop_message(fe, env, screen, drop);
    fe.note(format!("the quit's loading screen: message 0x14649424 {{{drop:#010x}}}"));
    if let Some(s) = fe.globe_scene.as_mut() {
        s.select_drop(drop);
    }
}

pub fn update(fe: &mut FrontEnd, env: &mut FeEnv) {
    if fe.ava.hub.on && listens(fe) {
        if !fe.quit_back.shown {
            fe.quit_back.shown = true;
            env.nav_events.push(ENABLE.into());
            fe.note("the quit's loading screen: the way out's prompt on");
        }
    } else {
        hide(fe, env);
    }
}

fn hide(fe: &mut FrontEnd, env: &mut FeEnv) {
    if std::mem::take(&mut fe.quit_back.shown) {
        env.nav_events.push(DISABLE.into());
        fe.note("the quit's loading screen: the way out's prompt off");
    }
}

#[cfg(test)]
mod tests;
