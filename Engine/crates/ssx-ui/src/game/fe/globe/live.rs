use super::*;
use crate::game::liveevents::front::Call;
use crate::game::liveevents::screen::Selection;

pub const EVENT_TIMER_ACTIVE: u16 = 0xEE;

pub fn selection(kind: i32, key: u32) -> Selection {
    match kind {
        1 => Selection::Range(key),
        2 => Selection::Peak(key),
        3 => Selection::Drop(key),
        other => Selection::Other(other),
    }
}

pub fn node_selected(fe: &mut FrontEnd, env: &mut FeEnv, selection: Selection) {
    env.values.set_bool(EVENT_TIMER_ACTIVE, false);
    fe.globe_selection = selection;
    if let Some(inv) = fe.equipment.inv.as_mut() {
        (inv.gear_mask, inv.level_limit) = (0, -1);
    }
    if fe.game_mode == 3 {
        fe.live_calls.push(Call::Select(selection));
    }
}

pub fn init_liveevents_mode(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.menu_selection = 2;
    fe.set_game_mode(env, 3);
    fe.fe_mode = 3;
    fe.note("init_liveevents_mode (0x8259A170): +0x7258 2, FE manager event 3 (game mode 3), mode 3");
    fe.note("message 0x32B67D88 {0, 0}");
}

pub fn init_explore_mode(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.menu_selection = 0;
    fe.set_game_mode(env, 0);
    fe.fe_mode = 0;
    fe.note("init_explore_mode (0x8259A0C0): FE manager event 2 (game mode 0), mode 0, +0x7258 0");
    fe.note("message 0x32B67D88 {0, 0}");
}

pub const RESERVED_DROP_COST: u16 = 0x231;
pub const BANK_ADJUSTMENT: u16 = 0x93;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalDrop {
    NotEnoughMoney,
    CustomPending,
    Stays,
    Equip { fee: i32 },
    HeadToHead,
}

pub fn global_drop(
    head_to_head: bool,
    member: bool,
    cost: i32,
    bank: i32,
    custom_status: i64,
    time_state: i32,
) -> GlobalDrop {
    let fee = if head_to_head || !member { cost } else { 0 };
    if fee > bank {
        return GlobalDrop::NotEnoughMoney;
    }
    if custom_status == 1 {
        return GlobalDrop::CustomPending;
    }
    if !(1..=3).contains(&time_state) {
        return GlobalDrop::Stays;
    }
    if head_to_head {
        return GlobalDrop::HeadToHead;
    }
    GlobalDrop::Equip { fee }
}

pub fn select_global_drop(fe: &mut FrontEnd, env: &mut FeEnv, drop: u32) -> bool {
    use crate::game::liveevents::ui;
    let bank = crate::game::bank::word(fe.profile.credits());
    let member = env.values.bool(ui::DROP_IS_MEMBER);
    let cost = env.values.int(ui::DROP_COST);
    let head_to_head = fe.executable.runs_head_to_head() && env.values.bool(ui::IS_HEAD_TO_HEAD_EVENT);
    let status = fe.career.event(drop).map_or(0, |e| e.custom_status);
    let time_state = env.values.int(ui::REMAINING_TIME_STATE);
    // PORT(choice): the drop of the event the player asked to watch (`event_join::watch`) is taken without its fee
    // and without the head-to-head way: a watcher enters nothing. The console had no spectator.
    if fe.event_join.watch.is_some_and(|(_, d)| d == drop) && (1..=3).contains(&time_state) {
        fe.note("Globe_SelectDrop (0x825EC100) on screen 0x11: the watched event's drop, no fee");
        fe.play_sound(2);
        return true;
    }
    let choice = global_drop(head_to_head, member, cost, bank, status, time_state);
    fe.note(format!("Globe_SelectDrop (0x825EC100) on screen 0x11: {choice:?}"));
    match choice {
        GlobalDrop::NotEnoughMoney => {
            env.nav_events.push("go_to_drop_cost_not_enough_money_popup".into());
            fe.play_sound(3);
            false
        }
        GlobalDrop::CustomPending => {
            super::custom_list::custom_branch(fe, env, drop);
            false
        }
        GlobalDrop::Stays => {
            fe.note("message 0x03C0FC45 (no listener on screen 0x11)");
            fe.play_sound(2);
            false
        }
        GlobalDrop::Equip { fee } => {
            crate::game::liveevents::fee::credit(&mut fe.profile, env.values, fee.wrapping_neg(), true, true);
            env.values.set_int(RESERVED_DROP_COST, fee);
            fe.note(format!("message 0x2D28E498 {{{drop:#010x}, {fee}, {bank}}}; message 0x03C0FC45"));
            fe.play_sound(2);
            true
        }
        GlobalDrop::HeadToHead => {
            fe.note("a head-to-head event: nothing taken (TU2 0x825B9E38…0x825B9E68); message 0x03C0FC45");
            fe.play_sound(2);
            true
        }
    }
}
