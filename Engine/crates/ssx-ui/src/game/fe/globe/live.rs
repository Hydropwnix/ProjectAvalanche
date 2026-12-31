//! The globe in game mode 3 (Global Events): the node handler 0x8238B320's parts that reach the live event manager,
//! and the nav's `init_liveevents_mode` / `init_explore_mode`.
// Docs/architecture/ridernet-gameevents.md §8

use super::*;
use crate::game::liveevents::front::Call;
use crate::game::liveevents::screen::Selection;

/// `HUD_EventTimerActive`, cleared by every node message (0x8238B320 (a)) and set by the manager's selection of a drop.
pub const EVENT_TIMER_ACTIVE: u16 = 0xEE;

/// The globe's selection of a node of `kind` (the `GLOBE_DataList` entry's word +4: 1 a range, 2 a peak, 3 a drop) and
/// `key`, as `SelectedGlobeNodeMessage` {kind, key} carries it.
pub fn selection(kind: i32, key: u32) -> Selection {
    match kind {
        1 => Selection::Range(key),
        2 => Selection::Peak(key),
        3 => Selection::Drop(key),
        other => Selection::Other(other),
    }
}

/// The node handler 0x8238B320's parts besides the panels (ppcdis `0x8238B320`–`0x8238BAFC`): (a) UI 0xEE = 0 for every
/// type (`0x8238B340`…`0x8238B34C`); (c) FE+0xFB4 / +0xFB8 the selection (`0x8238B3B4`, `0x8238B3D8`); (g) the
/// `EquipmentManager` (FE+0xF8C) +0x88 = 0 and +0x8C = −1 (0x8248B7F0 at `0x8238BA40`, 0x8248B838 at `0x8238BA4C`) for
/// every type, then the current mode's slot +0x24 (`0x8238BA54`…`0x8238BA70`): in game mode 3 the live event
/// manager's 0x82429400 ([`Call::Select`]). The panels of (f) and (h) and the geotag manager's recount are
/// [`write_panels`]'s.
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

/// The nav action `init_liveevents_mode` (on `go_to_globalrange`; thunk 0x8259A228 → 0x8259A170, registered by the
/// flow's provider at `0x8259EDA4`…`0x8259EDC4`): the flow's +0x7258 = 2 (`0x8259A190`, again at `0x8259A1CC`), the FE
/// manager's slot +0x34 (3, 0) — its event 3, game mode 3 (`0x8259A19C`…`0x8259A1A8`) — and slot +0x20 with 3, its mode
/// word +0x24 (`0x8259A1B0`…`0x8259A1C0`); then `FEGlobeNodeSelection` {0, 0} (`0x8259A1F0`), which the globe's screen
/// request takes.
pub fn init_liveevents_mode(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.menu_selection = 2;
    fe.set_game_mode(env, 3);
    fe.fe_mode = 3;
    fe.note("init_liveevents_mode (0x8259A170): +0x7258 2, FE manager event 3 (game mode 3), mode 3");
    fe.note("message 0x32B67D88 {0, 0}");
}

/// The nav action `init_explore_mode` (on `go_to_explorerange`; 0x8259A0C0): the FE manager's slot +0x34 (2, 0) — its
/// event 2, game mode 0 (`0x8259A0E0`…`0x8259A0F4`) — and slot +0x20 with 0 (`0x8259A0FC`…`0x8259A10C`), the flow's
/// +0x7258 = 0 (`0x8259A11C`), then `FEGlobeNodeSelection` {0, 0} (`0x8259A13C`).
pub fn init_explore_mode(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.menu_selection = 0;
    fe.set_game_mode(env, 0);
    fe.fe_mode = 0;
    fe.note("init_explore_mode (0x8259A0C0): FE manager event 2 (game mode 0), mode 0, +0x7258 0");
    fe.note("message 0x32B67D88 {0, 0}");
}

/// `USER_reserved_drop_cost` (3.02's UI 0x244): the fee the drop screen took, given back by a way back (0x825F7250 /
/// TU2 0x825C4AF8, 0x825EF450 / TU2 0x825BCD40) and cleared by the equipment save's end (0x825FAFC8 / TU2 0x825C8870).
pub const RESERVED_DROP_COST: u16 = 0x231;
/// `FE_BankAmount`'s pending adjustment (the FE manager's +0xA0 with "animated" adds the amount, 0x82402044…0x82402064).
pub const BANK_ADJUSTMENT: u16 = 0x93;

/// What `Globe_SelectDrop` (0x825EC100; 3.02's TU2 0x825B9860) does with a drop on the Global Events' drop screen
/// (0x11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalDrop {
    /// The fee (UI 0x59) is above the bank: the popup and the FE manager's sound 3, the screen stays.
    NotEnoughMoney,
    /// `UI_CustomEventStatus` 1 (a custom event waiting for its creation): the custom-event branch
    /// (`0x825EC7E8`…`0x825EC84C`), the custom-event screen's.
    CustomPending,
    /// `LIVEEVENT_remainingtimestate` (UI 0x167) is not 1–3: nothing taken, the screen stays.
    Stays,
    /// The fee taken (0 for a member) and the equipment screen.
    Equip { fee: i32 },
    /// 3.02's head-to-head event: the equipment screen with nothing taken and nothing reserved (TU2 0x825B9E38…
    /// 0x825B9E68 skip the charge, UI 0x244 and message 0x2D28E498); its fee is the heat's buy-in, taken at the
    /// ready-up (TU2 0x823F5CA0).
    HeadToHead,
}

/// The choice of 0x825EC100 on screen 0x11 (ppcdis `0x825EC454`…`0x825EC8A8`): the fee is `DROP_DropCost` (UI 0x59,
/// 0x825E6620) for a player who is not a member (`DROP_IsMember` UI 0x5B clear, `0x825EC504`…`0x825EC530`), else 0;
/// above the bank (the FE manager's +0x9C, `0x825EC460`; `0x825EC54C cmpw cr6,r30,r26`, signed) the popup; then by the
/// drop record's `UI_CustomEventStatus` (0x82406FC0, 0x8239CCF8: `0x825EC594`…`0x825EC5A4`) 1 the custom-event branch;
/// else UI 0x167 ∈ {1, 2, 3} (`0x825EC67C`…`0x825EC6A8`) takes the fee and goes on. 3.02 (TU2 0x825B9860,
/// `head_to_head`: `LIVEEVENT_IsHeadToHeadEvent`, its UI 0x1A9, read at TU2 0x825B9C64 and again at TU2 0x825B9E40)
/// takes `DROP_DropCost` (its 0x5D) as the fee of a head-to-head event whether a member or not (TU2 0x825B9C84…
/// 0x825B9CB0), compares it with the bank the same way (TU2 0x825B9CCC), and for such an event goes on without
/// taking it ([`GlobalDrop::HeadToHead`]); its custom branch and time state (its 0x16C, TU2 0x825B9DFC…0x825B9E28) as
/// the disc's.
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

/// 0x825EC100 on screen 0x11 for `drop` ([`global_drop`]; 3.02's TU2 0x825B9860 with its head-to-head event, UI 0x1A9,
/// with the title update alone); whether the equipment screen follows. Taking the fee: the FE manager's +0xA0 (−fee,
/// earned, animated) — 0x82402000: `Profile_AddCredits` and `FE_BankAmount`'s adjustment — at `0x825EC6B8`…
/// `0x825EC6D4` (TU2 0x825B9E6C…0x825B9E88, its vt+0xA4; [`crate::game::liveevents::fee::credit`]),
/// `USER_reserved_drop_cost` (0x231) = the fee (`0x825EC6E4`; TU2 0x825B9E94, its 0x244), message 0x2D28E498 {drop,
/// fee, bank, +0xA4, +0xA8} (`0x825EC760`; TU2 0x825B9F14); then message 0x03C0FC45 (`0x825EC780`; its listener
/// 0x82543A68 takes only the Explore screens) and the FE manager's sound 2 (`0x825EC784`…`0x825EC798`); with the fee
/// taken the drop current (0x759464C1, `0x825EC850`…`0x825EC88C`) and `GoToScreen(0x30)` (`0x825EC890`…
/// `0x825EC8A4`); a seed drop the custom-event branch ([`super::custom_list::custom_branch`]). The bank short of the
/// fee: nothing taken, `go_to_drop_cost_not_enough_money_popup` (`0x825EC554`…`0x825EC574`; TU2 0x825B9CD4…
/// 0x825B9CF4), which `ssxgame.nav`'s state `GlobalDrop` answers with the popup `ge_drop_cost_not_enough_money_confirm`
/// (`TXT_GE_DROP_COST_NOT_ENOUGH_MONEY`, "NEED MORE CREDITS"), and the FE manager's sound 3 (`0x825EC578`…
/// `0x825EC58C`).
pub fn select_global_drop(fe: &mut FrontEnd, env: &mut FeEnv, drop: u32) -> bool {
    use crate::game::liveevents::ui;
    // (the fee is an int of the UI's: the balance saturated to a word compares with it as the whole balance does)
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
