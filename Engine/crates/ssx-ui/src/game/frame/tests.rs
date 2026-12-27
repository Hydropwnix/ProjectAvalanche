use super::*;
use crate::game::fe::FrontEnd;
use crate::game::fe::fade::FADE_IN;
use crate::game::fe::frame_state::FrameState;

fn fe_update(ui: &mut GameUi) {
    let (mut vm, mut lib, mut player) = (Vm::new(), crate::display::tests::empty_lib(), Player::new());
    ui.fe_update(&mut vm, &mut lib, &mut player, 1.0 / FE_HZ, None);
}

fn fe(ui: &GameUi) -> &FrontEnd {
    ui.fe.as_ref().expect("a front end")
}

#[test]
fn a_frame_state_switchs_iteration_runs_no_states_step() {
    let mut ui = GameUi::for_tests(nav::Nav::default());
    ui.fe = Some(FrontEnd::without_data(ssx_assets::career::CareerDb::default()));
    ui.fe.as_mut().expect("a front end").fade_message(FADE_IN, 1.0, 0.0);
    fe_update(&mut ui);
    let (remaining, updates, time) = (fe(&ui).fader.remaining, fe(&ui).updates, fe(&ui).time);
    assert!(remaining < 1.0, "the startup's meta update steps the fader");
    ui.fe.as_mut().expect("a front end").switch_frame_state(FrameState::Level);
    fe_update(&mut ui);
    assert_eq!(fe(&ui).fader.remaining, remaining, "no state's step at the switch");
    assert_eq!(fe(&ui).updates, updates + 1, "the loop counts the switch's iteration");
    assert!(fe(&ui).time > time);
    assert!(fe(&ui).level_loading());
    fe_update(&mut ui);
    assert!(fe(&ui).fader.remaining < remaining, "the loading branch's level start steps it (0x8239A570)");
}

#[test]
fn the_levels_loading_branch_runs_the_level_start_in_the_meta_updates_place() {
    let mut ui = GameUi::for_tests(nav::Nav::default());
    let mut front = FrontEnd::without_data(ssx_assets::career::CareerDb::default());
    front.switch_frame_state(FrameState::Level);
    ui.fe = Some(front);
    fe_update(&mut ui);
    ui.fe.as_mut().expect("a front end").movie_finished_latch = true;
    for _ in 0..3 {
        fe_update(&mut ui);
    }
    assert!(fe(&ui).movie_finished_latch, "the level's start has no movie's end latch");
    ui.hud_ready();
    assert!(!fe(&ui).level_loading());
    fe_update(&mut ui);
    assert!(!fe(&ui).movie_finished_latch, "the meta update past the loading branch takes it");
}
