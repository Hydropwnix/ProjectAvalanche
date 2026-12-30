use bevy::prelude::{info, warn};
use ssx_ui::game::GameUi;
use ssx_ui::game::fe::MapLaunch;

use super::{Shell, Stage};
use crate::shell::game_level::LevelGame;
use crate::shell::relaunch::MapRelaunch;

// PORT(choice): 30 s, a network session's own bound on the quit's return (`live.rs`'s `EQUIPMENT_WAIT_S`: the quit
// staging's loading screen and the level's teardown take a few seconds); the console has no scripts to relaunch for.
const RELAUNCH_WAIT_S: f64 = 30.0;

#[derive(Debug)]
pub(super) struct Relaunch {
    map: MapLaunch,
    event_type: i64,
    quit_asked: bool,
    advanced_at: Option<f64>,
    menus_since: Option<f64>,
}

impl Shell {
    pub(super) fn relaunch_frame(&mut self, ui: &mut GameUi, level: Option<&LevelGame>, r: &mut MapRelaunch) {
        if let Some(why) = self.relaunch_lost.take() {
            fail(r, &format!("the level launched again did not come up: {why}"));
        }
        if std::mem::take(&mut r.asked) && self.relaunch.is_none() {
            let map =
                self.launch.as_ref().filter(|_| self.stage == Stage::Level).map(|l| (l.map.clone(), l.event_type));
            match map {
                Some((Some(map), event_type)) => {
                    info!("shell: the local host's relaunch of the map {}: the level is left", map.id);
                    let run = Relaunch { map, event_type, quit_asked: false, advanced_at: None, menus_since: None };
                    self.relaunch = Some(run);
                    r.pending = true;
                }
                Some((None, _)) => fail(r, "the level's launch is not a map's"),
                None => fail(r, "no level is up"),
            }
        }
        let now = self.host.time;
        let Some(run) = self.relaunch.as_mut() else { return };
        match self.stage {
            Stage::Level => {
                let results = level.is_some_and(LevelGame::results_shown);
                let post_race = ui.fe.as_ref().is_some_and(|fe| fe.post_race.active);
                if run.quit_asked {
                    return;
                }
                if post_race {
                    run.quit_asked = true;
                    info!("shell: the relaunch: the post-race menu's quit");
                    ui.fe_call(|fe, env| ssx_ui::game::fe::postrace::action(fe, env, "A_GameQuitStage"));
                } else if results {
                    let at = *run.advanced_at.get_or_insert_with(|| {
                        info!("shell: the relaunch: the results advance to the post-race menu");
                        ui.fe_call(|fe, env| ssx_ui::game::fe::flow::results_advance(fe, env, false));
                        now
                    });
                    if now - at > RELAUNCH_WAIT_S {
                        self.relaunch = None;
                        fail(r, &format!("the post-race menu did not come within {RELAUNCH_WAIT_S:.0} s"));
                    }
                } else {
                    run.quit_asked = true;
                    info!("shell: the relaunch: the level is left (go_to_quit_stage)");
                    ui.nav.raise("go_to_quit_stage");
                }
            }
            Stage::Loading => {}
            Stage::Menus => {
                let since = *run.menus_since.get_or_insert(now);
                if !ui.menus_settled() || ui.fe.is_none() {
                    if now - since > RELAUNCH_WAIT_S {
                        self.relaunch = None;
                        fail(r, &format!("the menus did not settle within {RELAUNCH_WAIT_S:.0} s of the level's quit"));
                    }
                    return;
                }
                let Some(run) = self.relaunch.take() else { return };
                info!("shell: the relaunch: the map {} in {} launched again", run.map.id, run.map.mode);
                let (map, event_type) = (run.map, run.event_type);
                ui.fe_call(|fe, env| ssx_ui::game::fe::flow::launch_map(fe, env, map, event_type));
                (r.pending, r.launched) = (false, true);
                self.relaunched = true;
            }
        }
    }
}

fn fail(r: &mut MapRelaunch, why: &str) {
    warn!("shell: the local host's relaunch does not happen: {why}");
    (r.pending, r.launched, r.failed) = (false, false, Some(why.to_string()));
}
