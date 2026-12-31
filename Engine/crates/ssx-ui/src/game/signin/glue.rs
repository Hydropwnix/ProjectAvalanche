//! The sign-in op over the game's RiderNet components (`Docs/architecture/ridernet-signin-op.md` §4): the op's and the
//! check's requests performed once a frame after RiderNet's step — step 6 the friends' sign-in sync, step 7 the board
//! read into [`Boards`], step 8 the live events' drops, step 9 the feed manager's sync of the [`Wall`], state 10 the
//! feed manager's functor ([`ServerActivity`]) — and the port's stand-ins for the console's Xbox Live and Blaze
//! inputs, each a `PORT(choice)` at its site.

use std::collections::VecDeque;

use ssx_assets::career::profile::Profile;
use ssx_ridernet_proto::{DropKey, EntityId, Online};

use super::check::{self, Check};
use super::login::{self, Controller, Ctx, EntitlementJob, Event, Hub};
use super::online::{Received, StateChanged};
use super::{Flags, Inputs, LOGGED_IN, Request, SignInOp};
use crate::game::activity::push::ServerActivity;
use crate::game::activity::sync::SyncOp;
use crate::game::activity::wall::{Reader, Wall};
use crate::game::friends::Friends;
use crate::game::liveevents::cache::EventCache;
use crate::game::notifications::Notifications;
use crate::game::records::board::Boards;
use crate::game::records::fetch::BoardFetch;
use crate::game::records::rows::board_entities;
use crate::game::ridernet::Link;
use crate::game::values::UiValues;

/// `dp_background_transition.transitionState`, which the op's constructor sets (0x824B23B0) and 0x82397890 before it.
const TRANSITION_STATE: u16 = 0x2E;
/// `USER_EAServerNotAvailable`, which the failed op's text reads (0x823976C0, 0x824ADB28: `FUN_823672F8(0x230)`).
const EA_SERVER_NOT_AVAILABLE: u16 = 0x230;

/// 3.02's OnlineManager byte +0x66A, the head-to-head switch the sign-in op's destructor copies to UI 0x1A8
/// (`LIVEEVENT_IsHeadToHeadEnabled`; `Docs/research/ridernet/r10c-t24-h2h-flag-before-config.md` §3.3, §5). The
/// manager's 0x6B8 bytes come from the "Online" heap category, whose fill byte is 0xCD (TU2 0x82531130 `li r4,0xcd` →
/// TU2 0x8236E328 `stw r4,0x1c8(r3)`, its flags |= 6 at TU2 0x8253114C); every allocation of it is filled with that
/// byte before the constructor runs (TU2 0x82371CD4…0x82371D08: flag 0x2 → the allocator's vt+0x30 with r5 =
/// [+0x1C8]), and neither the constructor (TU2 0x8286D620 writes +0x670…+0x6B4) nor the configuration block's reset
/// (TU2 0x8286B830) writes +0x66A. Its one store is the configuration's answer handler TU2 0x8286BBD8: only on status 0
/// (TU2 0x8286BBFC…0x8286BC00) and only when the answer carries `h2h_enabled` (TU2 0x8286BEE0…0x8286BEE8), the value
/// != 0 (TU2 0x8286BEFC…0x8286BF04 `stb r10,0x66a(r27)`). So it is 0xCD until such an answer, and an answer without
/// the key, a failed one and a sign-out leave it as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeadToHeadByte(pub u8);

impl HeadToHeadByte {
    /// The "Online" category's fill byte (TU2 0x82531130), the byte's value when the manager is made.
    pub const ONLINE_FILL: u8 = 0xCD;

    /// A status-0 configuration answer: with `h2h_enabled` (as the service sends it, already the value != 0) the store
    /// TU2 0x8286BF04; without the key (`None`) none.
    pub fn answer(&mut self, h2h_enabled: Option<bool>) {
        if let Some(enabled) = h2h_enabled {
            self.0 = u8::from(enabled);
        }
    }
}

impl Default for HeadToHeadByte {
    /// The manager as the "Online" category's allocation leaves it (TU2 0x82371CD4…0x82371D08).
    fn default() -> Self {
        HeadToHeadByte(Self::ONLINE_FILL)
    }
}

/// Who made the op.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Creator {
    /// 0x824ADCF0: state 9 of the profile sign-in job.
    Boot,
    /// 0x82397890: `FEOnlineStartSigninMessage`.
    StartSignIn,
    /// 0x8251DA90: the results object's request (0x8251DD08 state 0), its end 0x8251D858.
    Results,
    /// 0x8251DA90 of a repost's results object (+0x1BC set: 0x8247D860 with the byte 1, `FERepostResultsMessage` {0}),
    /// its end that object's 0x8251D858. Each op's end goes to the object that made it (its functor), so a repost's
    /// end and a run's are told apart.
    Repost,
    /// 0x82460D20: the feed's op, a type-4 notification's execute (the switch 0x82460A38), its end 0x8245F3E0
    /// ([`super::feed`]).
    Feed,
}

impl Creator {
    /// Whether every op's end is kept until taken. Each feed op holds its own copy of the functor (0x8239D278 of the
    /// holder 0x824B2450 made), and the console runs each op's end 0x8245F3E0 (the activity manager's, on nothing an op
    /// owns); the port keeps them all. For the other creators the port keeps one end each (a later start or end drops
    /// an earlier one nobody took), as before.
    fn keeps_each_end(self) -> bool {
        self == Creator::Feed
    }
}

/// What the frame works with.
pub struct Parts<'a> {
    pub online: &'a mut dyn Online,
    pub link: Link,
    /// The online pass manager's byte (`activity::online_pass` of the service's configuration).
    pub pass: bool,
    /// Title update 3.02 applies (`Executable::runs_head_to_head`): its configuration key `h2h_enabled` and the sign-in
    /// op's destructor's copy of it ([`SignIn::h2h_byte`]). Head-to-head is 3.02's alone: the disc's +0x66A is
    /// `bigworld_enabled` and its destructor (0x824AFB28…0x824AFBBC) copies nothing to UI 0x1A8.
    pub head_to_head: bool,
    /// The configuration's `h2h_enabled` as the last answer of this session carried it (none: no answer, or one
    /// without the key).
    pub h2h_enabled: Option<bool>,
    /// 3.02's locale code of the game's language ([`crate::game::locale::online_locale`]), which step 9 sends as command
    /// 18's `LANG`.
    pub locale: u32,
    pub friends: &'a mut Friends,
    pub boards: &'a mut Boards,
    pub wall: &'a mut Wall,
    pub events: &'a mut EventCache,
    pub notifications: &'a Notifications,
    pub server_activity: &'a mut Option<ServerActivity>,
    /// The drop database's Explore drops (`FUN_8239FF30` with UI_DropType 0, 0x8249F468), ascending.
    pub explore_drops: &'a [DropKey],
    /// `FUN_825050B0`: the game's RiderNet's own account.
    pub own: Option<EntityId>,
    /// Where the ask for `own` stands (`RiderNet::account`): the login waits for it (`Wait::Login`).
    pub account: crate::game::ridernet::Account,
    /// The port's layer is on: a suspension's refusal waits for its popup (`login::AccountPopup`).
    pub port_popup: bool,
    pub profile: &'a mut Profile,
    /// `FUN_82EABF40` of `FUN_82EACAF0(drop)`: the drop is a `ui_drop` of the game with a `ge_drop`.
    pub known_drop: &'a dyn Fn(DropKey) -> bool,
    /// `FUN_824616D0` of the drop: `FUN_8241BD00` of `FUN_82EACAF0(drop)` gives 0 (`UI_EventType` 5 to 7; the zeroed
    /// default record of a drop not of the game gives type 0, so false).
    pub timed_drop: &'a dyn Fn(DropKey) -> bool,
    pub values: &'a mut UiValues,
    /// The store a developer wall's equipment update is granted into (the sync's reader, 0x8248B708).
    pub store: crate::game::activity::equipment::Store<'a>,
}

/// What the op waits for: a sub-op of the OpProcessor (the check, the feed manager's sync), stepped in its pass, or a
/// job of the online manager's list +0x678 (the login controller, the entitlement job, the friends' lists, a board
/// read), ticked in the online manager's update ([`SignIn::job_ticks`]).
enum Wait {
    None,
    Check(Check),
    Login(Controller),
    ShortLogin(EntitlementJob),
    Lists,
    /// The board read with its end once the hub's pump handed over its last answer (`Ok`: every drop answered), which
    /// the job's next tick reports.
    Boards {
        fetch: BoardFetch,
        ended: Option<bool>,
    },
    Sync(Box<SyncOp>),
}

struct Running {
    creator: Creator,
    op: SignInOp,
    wait: Wait,
    /// A sub-op this op made in the OpProcessor's current pass (appended at its tail by 0x8241BAE8), which the pass
    /// still steps ([`SignIn::op_pass`]).
    appended: bool,
}

/// The op's runner, the check of the profile sign-in job's state 7, and the port's hub state.
#[derive(Default)]
pub struct SignIn {
    /// `DAT_838C7300`: check sub-ops made since the last reset 0x824AE770 (by the boot flow 0x82396D78, 0x82397890,
    /// 0x8251DA90 and 0x82460A38 before their jobs).
    checks: u32,
    /// The hub's user 0: the online manager with its state ring and +0x6B0, the user component with the privilege
    /// gate and `logout`.
    pub hub: Hub,
    /// `StateChangedMsg@Online` posted by the online manager's update and not yet taken by the frame around it
    /// ([`SignIn::post`]), with what its own receiver 0x8289BED0 asked; at most a ring's worth.
    posted: VecDeque<(StateChanged, Received)>,
    /// The job list's ops: 0x824B23C0 appends each (0x8241BAE8), and the list's pass 0x8241B960 updates every job once
    /// (vtable +8) and removes the ones whose update answers 2.
    ops: Vec<Running>,
    /// A board read whose op did not wait for it (+0x1F clear).
    boards_running: Option<BoardFetch>,
    /// The user component's published events the last hub's pump walked to the listeners (its scheduler's tick), for
    /// the online manager's jobs at their next tick ([`SignIn::job_ticks`]).
    published: Vec<Event>,
    /// The profile sign-in job's check (its state 7, 0x824ACE88) and, once ended, its result.
    boot_check: Option<Check>,
    boot_check_end: Option<u32>,
    ended: VecDeque<(Creator, End)>,
    /// A connect job's start (a check's, the entitlement job's) asked for the service's check
    /// ([`SignIn::take_connect`]).
    connect: bool,
    /// A check reached its state 8: the drop database's rebuild ([`SignIn::take_drop_db`]).
    drop_db: bool,
    /// What the checks did to the store manager, in their order ([`SignIn::take_store`]).
    store: Vec<check::Store>,
    /// The port's session as the last frame saw it ([`SignIn::session_changed`]).
    session: Option<bool>,
    /// VOnlinePassManager's byte +0x0C (`isLicensed` 0x824B2DA0): 0 from its constructor (0x824B2DD4), set by
    /// 0x824B3428 at the op's checks and never cleared (its only stores are 1, 0x824B3654 / 0x824B369C), so it outlives
    /// a sign-out (`Docs/research/ridernet/r10b-onlinepass.md` §5, §7.2).
    pub licensed: bool,
    /// 3.02's OnlineManager byte +0x66A ([`HeadToHeadByte`]): 0xCD from the manager's allocation (FMOnline's getter
    /// TU2 0x823A4720 makes the manager once and keeps it at [TU2 0x8388F1F0], TU2 0x823A4734…0x823A4780; the port's
    /// `SignIn` is made once with the front end), 1 or 0 once a configuration answer carried `h2h_enabled`, kept
    /// through a later answer without the key and a sign-out.
    pub h2h_byte: HeadToHeadByte,
    /// The byte a destroyed op copied to UI 0x1A8 (`LIVEEVENT_IsHeadToHeadEnabled`) this frame, the last one's
    /// ([`SignIn::take_h2h_copy`]).
    h2h_copy: Option<u8>,
    /// The busy icon's reason +0xA8 as the ops left it since the last call ([`SignIn::take_busy`]): the constructor
    /// sets it (0x824B2394 `bl 0x82586310`: 0x838CCFA8 = 1, then 0x82586170; 3.02's TU2 0x8247B804 `bl 0x825513B8`),
    /// the destructor clears it (0x824AFB70 `bl 0x82586328`: = 0, then 0x82586170; 3.02's TU2 0x82478FD4 `bl
    /// 0x825513D0`), whatever other op runs.
    busy: Option<bool>,
    pub notes: Vec<String>,
}

/// An op's end: its result (the callback 0x8241B918's argument) and, for a result other than 0, the text its creator's
/// callback writes into UI 0x99 (`FE_PopupBody`: 0x824ADB28 for the profile sign-in job's op, 0x823976C0 for
/// `FEOnlineStartSigninMessage`'s), read at the end ([`super::failure_text`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct End {
    pub result: u32,
    pub text: Option<&'static str>,
}

impl std::fmt::Debug for SignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignIn")
            .field("checks", &self.checks)
            .field("hub", &self.hub.state())
            .field("state", &self.hub.manager.state())
            .field("ops", &self.ops.iter().map(|r| (r.creator, r.op.state, r.op.result)).collect::<Vec<_>>())
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

impl SignIn {
    /// 0x824AE770: `DAT_838C7300` = 0 (the boot flow 0x82396D78 calls it before it makes the profile sign-in job).
    pub fn reset_checks(&mut self) {
        self.checks = 0;
    }

    /// The profile sign-in job's state 7 (0x824ACE88): the check with {user, 0, !Live bit, 1}, its callback
    /// 0x824ACDD8 taking the job to state 9 ([`SignIn::take_boot_check`]).
    pub fn start_boot_check(&mut self, user: u32, live: bool) {
        self.checks = self.checks.saturating_add(1);
        let flags = check::Flags { user, skip_dime: false, config: !live, apply_tuning: true };
        self.boot_check = Some(Check::new(flags, self.checks == 1));
        self.notes.push(format!("the sign-in job's check (0x824AECB0, first since the reset: {})", self.checks == 1));
    }

    /// The boot check's result once it ended.
    pub fn take_boot_check(&mut self) -> Option<u32> {
        self.boot_check_end.take()
    }

    /// The factory 0x824B23C0 → 0x824B21B0 with `flags` (UI 0x2E set), appended to the job list (0x8241BAE8; neither
    /// looks for an op that runs, so a second one runs beside the first). An end of an earlier op of the same creator
    /// that nobody took is dropped, but the feed's ([`Creator::keeps_each_end`]).
    pub fn start(&mut self, creator: Creator, flags: Flags, values: &mut UiValues) {
        values.set_int(TRANSITION_STATE, 1);
        self.busy = Some(true);
        if !creator.keeps_each_end() {
            self.ended.retain(|(c, _)| *c != creator);
        }
        self.notes.push(format!("the online sign-in op 0x824B21B0 made by {creator:?}: {flags:?}"));
        // the constructor's slot +0xB0 with 0 on component 0 (0x824B22C0 … 0x824B22D0, no branch before it): the
        // privilege gate cleared by every op
        self.hub.component.slot_b0(false);
        self.ops.push(Running { creator, op: SignInOp::new(flags), wait: Wait::None, appended: false });
    }

    /// `FEOnlineStartSigninMessage` (0x4F4EBFD3) handled (0x82397890): UI 0x2E = 1, the check count reset
    /// (0x824AE770), the op made with the flags {UI 0x229's user, +0x1C, +0x1F} (its end: 0x823976C0). The port holds
    pub fn start_sign_in_message(&mut self, values: &mut UiValues) {
        values.set_int(TRANSITION_STATE, 1);
        self.reset_checks();
        let user = values.int(crate::game::fe::pads::USER_CONTROLLER_ID) as u32;
        self.start(Creator::StartSignIn, Flags::start_sign_in(user), values);
    }

    /// The results object's request 0x8251DA90: the check count reset (0x824AE770) and the op made with the flags
    /// {+0x110's user, +0x18 the online data cache's new-friend count (0x82412858) above 0, +0x1E +0x1BC clear}.
    /// `repost`: the object's +0x1BC, the byte 0x8247D860 hands 0x8251ABA8 — 0 from the results and the failed results
    /// (0x82482058 / 0x82481B78), 1 from `FERepostResultsMessage` {0} (0x82383AB8 at `0x82383B40`).
    pub fn start_results(&mut self, user: u32, new_friends: i32, repost: bool, values: &mut UiValues) {
        self.reset_checks();
        let creator = if repost { Creator::Repost } else { Creator::Results };
        self.start(creator, Flags::results(user, new_friends > 0, !repost), values);
    }

    /// The feed's op (0x82460D20 at 0x82460E70 … 0x82460EA4): the check count reset (0x824AE770), then the op made with
    /// the flags {UI 0x229's user, +0x18, +0x1A, +0x1C … +0x1F} and appended. The rest of 0x82460D20 (UI 0x214 / 0x215,
    /// message 0xFCCD4EB8) is the front end's ([`super::feed::start`]).
    pub fn start_feed(&mut self, values: &mut UiValues) {
        self.reset_checks();
        let user = values.int(crate::game::fe::pads::USER_CONTROLLER_ID) as u32;
        self.start(Creator::Feed, Flags::feed(user), values);
    }

    /// The oldest end for `creator` (its callback 0x8241B918 with the result), once.
    pub fn take_end(&mut self, creator: Creator) -> Option<End> {
        let at = self.ended.iter().position(|(c, _)| *c == creator)?;
        self.ended.remove(at).map(|(_, end)| end)
    }

    /// Whether a connect job's start asked for the service's check since the last time (the caller sends it:
    /// `RiderNet::connect`).
    pub fn take_connect(&mut self) -> bool {
        std::mem::take(&mut self.connect)
    }

    /// Whether a check reached its state 8 since the last time: db+0x68 set (0x824AF1B0) and FMGameRender's rebuild
    /// 0x823F4470 called (0x824AF1B8); the caller rebuilds ([`crate::game::drop_db::check_rebuild`]).
    pub fn take_drop_db(&mut self) -> bool {
        std::mem::take(&mut self.drop_db)
    }

    /// What the checks did to the store manager since the last time, in their order (the caller applies it:
    /// [`op_processor_pass`]).
    pub fn take_store(&mut self) -> Vec<check::Store> {
        std::mem::take(&mut self.store)
    }

    /// Whether the port's RiderNet session started or ended since the last call (the first call sees no change).
    pub fn session_changed(&mut self, link: Link) -> bool {
        let held = live_bit(link);
        self.session.replace(held).is_some_and(|before| before != held)
    }

    /// Whether an op runs.
    pub fn running(&self) -> bool {
        !self.ops.is_empty()
    }

    /// The first op's state word, while one runs.
    pub fn state(&self) -> Option<u32> {
        self.ops.first().map(|r| r.op.state)
    }

    /// Whether the online manager's state +0x6B0 is 6 (AUTHENTICATED posted).
    pub fn logged_in(&self) -> bool {
        self.hub.manager.state() == LOGGED_IN
    }

    /// The online manager's state +0x6B0: the last `StateChangedMsg@Online` value its update posted (0x8289BEF4), the
    /// one state the sign-in op, its check and the login read.
    pub fn status(&self) -> i32 {
        self.hub.manager.state()
    }

    /// The online manager's update, step 1 (0x8289C178 → 0x828A7BB0): the changes the ring kept, each received by
    /// 0x8289BED0 (+0x6B0), and with the ones the last [`SignIn::frame`] posted, for the other receivers in order.
    pub fn post(&mut self) -> Vec<(StateChanged, Received)> {
        self.post_ring();
        self.posted.drain(..).collect()
    }

    fn post_ring(&mut self) {
        for posted in self.hub.manager.post() {
            if self.posted.len() == super::online::RING_SLOTS - 1 {
                self.posted.pop_front();
            }
            self.posted.push_back(posted);
        }
    }

    fn inputs(&self, p: &Parts<'_>) -> Inputs {
        // Docs/architecture/ridernet-signin-op.md §4.1
        // PORT(choice): the op's Xbox Live queries read the port's RiderNet: `FUN_824ACB28` is `status::xam_state` (2
        // while the port holds a RiderNet session); `FUN_824ACBD8` (bit 0, Live-enabled, of XamUserGetSigninInfo
        // 0x8287D1D8's flags) is set while the port holds a RiderNet session, connected or not. The store manager's
        // byte +0x2DC is clear: its only writer, 0x82563808, runs from the notification handler 0x8252B6B8 on
        // notification 0xD1C02001, which the PC never receives.
        Inputs {
            xam: super::status::xam_state(p.link),
            live: live_bit(p.link),
            status: self.status(),
            events_answered: p.events.answered,
            store_flag: false,
            // `isLicensed` after the op's check (0x824B3428 runs before the op's one reader, 0x824B0B60)
            pass: self.licensed || p.pass,
        }
    }
}

/// One step of a check (its step 0x824AF088 in the OpProcessor's pass) and the answers the port gives at once; the
/// check's result when it ended.
fn step_check(
    check: &mut Check,
    hub: &mut Hub,
    drop_db: &mut bool,
    store: &mut Vec<check::Store>,
    notes: &mut Vec<String>,
) -> Option<u32> {
    // the check's state 0 reads the online manager's +0x6B0 (0x824AF108)
    match check.step(hub.manager.state()) {
        Some(check::Request::Config { byte }) => {
            // 0x824AE878 → 0x8289D2B0: the connect job made and appended to the online manager's list +0x678, whose
            // next pass (the next online manager's update) starts it
            check.job = Some(login::ListedConnect::Made);
            notes.push(format!("the check's connect job made (0x824AE878 → 0x8289D2B0, byte {byte})"));
        }
        // Docs/research/ridernet/r10b-x27-store-events-without-purchase.md §10.1
        // PORT(choice): the catalogue load (0x824AEA48 → 0x8249BE40) runs whole within this step: the loader's read of
        // `dimecfg.xml`, DIME's pass and its store events reach the store's handler 0x8249DC30 before the check's next
        // step (the caller applies [`check::Store::Load`] after this frame's steps), and the loader's completion
        // 0x824AE800 takes the state on at once; so the first 0xDEA15001 of a session always finds store+0x50 clear
        // (the DLC task's callback sets it two steps later) and posts only 0xEAE4E621. The drop database is rebuilt
        // after the sign-in all the same: by the check's own state 8 (0x823F4470) and by the meta update's +0x1FD8
        // post (X26, `fe::flow::rebuild_post`). The PC port is single-threaded. The console ran the pass on the DIME
        // thread (the pump 0x82906C68 at 0x829128B8, one machine message per pump and a 50 ms sleep after each) and
        // handed its events over the EAStore listener's queue, one per store pump (0x831366F8 at 0x8249DE78, in the
        // meta update at 0x823994E4), while the loader and the check went on in the meta update's queue tick
        // (0x8241B960 at 0x823994C4): both orders occur there, and a first 0xDEA15001 after the DLC task's answer also
        // queues the DLC task (0x8249C000) and rebuilds the drop database (0xE8A4902F).
        Some(check::Request::Dime) => {
            store.push(check::Store::Load);
            check.on_answer();
        }
        // Docs/architecture/ridernet-signin-op.md §3
        // PORT(choice): the tuning download (0x824AE998) fetches a file from EA's servers, which the port does not run;
        // its callback 0x824AE7F0 takes the state on whatever the answer, so the check goes on at once.
        Some(check::Request::Tuning) => check.on_answer(),
        Some(check::Request::DimeSkipped) => {
            store.push(check::Store::LoadDue);
            notes.push("the check skips DIME (+0x14): store +0x52 set".into());
        }
        // the DLC task 0x824AE908 → 0x8249C000 as the port runs it (`economy::dlc_task`), its callback 0x824AE7D0
        Some(check::Request::Dlc) => {
            check.on_dlc(crate::game::economy::dlc_task());
            store.push(check::Store::DlcArmed);
        }
        Some(check::Request::DropDb) => {
            *drop_db = true;
            notes.push("the check's drop database step (+0x68, 0x823F4470)".into());
        }
        Some(check::Request::End { result }) => return Some(result),
        None => {}
    }
    None
}

/// A check's connect job ticked in the online manager's list ([`login::ListedConnect::tick`]): its start at the first
/// tick (the port's check asked for unless a connection is in progress), and at its end the callback 0x824AE7B8 (+0x18
/// = the job's reason, the check's state one on; it dispatches nothing: the check's next step is the OpProcessor's).
fn tick_check_connect(check: &mut Check, hub: &mut Hub, connect: &mut bool, notes: &mut Vec<String>) {
    let Some(job) = check.job.as_mut() else { return };
    let (end, start) = job.tick(hub);
    if let Some(start) = start {
        *connect |= start != login::Start::Wait;
        notes
            .push(format!("the check's connect job's first tick (0x828A8D50): {start:?} at hub state {}", hub.state()));
    }
    if let Some(reason) = end {
        check.job = None;
        check.on_config(reason);
        notes.push(format!("the check's connect job ended: {reason} (0x824AE7B8)"));
    }
}

/// A check's connect job's answer in the hub's pump ([`login::ListedConnect::answer`]).
fn answer_check_connect(check: &mut Check, link: Link) {
    if let Some(job) = check.job.as_mut() {
        job.answer(link);
    }
}

impl SignIn {
    /// One FE update's two parts in its order, for a driver without the FE update: [`SignIn::online_update`], then
    /// [`SignIn::op_pass`].
    pub fn frame(&mut self, p: &mut Parts<'_>) {
        self.online_update(p);
        self.op_pass(p);
    }

    /// The online manager's update as far as the sign-in reads it (0x8289C178, from 0x823CE998 → 0x8289CBA8 in the
    /// front end's and the startup states before their meta update, from `FMOnline`'s slot +0x14 → 0x8289CBF0 in the
    /// level's): its ring and the sign-in's jobs of its list +0x678 ([`SignIn::job_ticks`]), then the hub's pump
    /// ([`SignIn::pump`]). A driver that hands a connect job's start to the service before the pump calls the two
    /// itself (`online_update` of this module).
    pub fn online_update(&mut self, p: &mut Parts<'_>) {
        self.job_ticks(p);
        self.pump(p);
    }

    /// The hub's pump after the online manager's update (0x82FA66B0 / 0x82FA66D8, 0x8289CBC8 / 0x8289CC10): the login's
    /// part ([`login::pump`]: the scheduler's tick with the user component's published events and its `logout` jobs,
    /// the pump on the port's link (its changes posted by the next update), the login controllers' listeners, notifies
    /// and requests, `XboxLogin`'s reply; the events walked kept for the jobs' next ticks), the answers the jobs wait
    /// for ([`SignIn::answers`]), a board read nobody waits for and the wall's requests to their answers.
    pub fn pump(&mut self, p: &mut Parts<'_>) {
        let mut controllers: Vec<&mut Controller> = self
            .ops
            .iter_mut()
            .filter_map(|run| match &mut run.wait {
                Wait::Login(controller) => Some(controller),
                _ => None,
            })
            .collect();
        let events = login::pump(&mut Self::ctx(&mut self.hub, p), &mut controllers);
        self.published.extend(events);
        // the configuration's answer (3.02's handler TU2 0x8286BBD8 stores +0x66A)
        if p.head_to_head {
            self.h2h_byte.answer(p.h2h_enabled);
        }
        self.answers(p);
        if p.link == Link::SignedOut && p.wall.in_flight() {
            p.wall.cancel(p.online);
        }
        if let Some(fetch) = self.boards_running.as_mut()
            && fetch.update(p.online, p.boards).is_some()
        {
            self.boards_running = None;
        }
        p.wall.poll(p.online);
        self.notes.append(&mut self.hub.component.notes);
    }

    /// The online manager's update's step 1, its ring posted (0x828A7BB0; kept for the receivers when the caller did not
    /// post it first: [`SignIn::post`]), and the sign-in's jobs of its list +0x678, which its step 2, the pass
    /// 0x8289BF50, ticks once each (vtable +0xC) before the hub's pump (0x8289C1A4, then 0x8289CBC8): the checks' connect jobs
    /// (0x8289D2B0), the login controller (0x824B0D50 → 0x825375C8, appended by 0x8289D258), the entitlement job
    /// (0x824AF8C0 → 0x8289D338), the friends' lists (0x8289D448) and a board read the op waits for (0x8289D258), each
    /// with the user component's events the last pump walked to its listener. A job that ended runs its completion
    /// 0x828A14D0 in its tick, whose callback — 0x824AF668, 0x824AF720, 0x824AF430, 0x824AF4B8 — dispatches the op's
    /// next step at once (0x824B0FE0); a check's connect job's callback 0x824AE7B8 only takes the check's state on. A
    /// job a callback makes is appended at the list's tail and its first tick, in this pass, only sends (GetLists'
    /// state 0, 0x828AA40C…0x828AA530; the board read's start), which the request's making here does.
    pub fn job_ticks(&mut self, p: &mut Parts<'_>) {
        self.post_ring();
        let events = std::mem::take(&mut self.published);
        if let Some(check) = self.boot_check.as_mut() {
            tick_check_connect(check, &mut self.hub, &mut self.connect, &mut self.notes);
        }
        let mut ops = std::mem::take(&mut self.ops);
        for run in &mut ops {
            if let Some(requests) = self.tick(run, p, &events) {
                run.wait = Wait::None;
                self.perform(run, requests, p);
            }
        }
        self.ops = ops;
        self.notes.append(&mut self.hub.component.notes);
    }

    /// The answers the hub's pump hands the sign-in's jobs, each setting its job's state for the job's next tick: the
    /// checks' connect jobs' configuration (0x828A8B80), the entitlement job's connect job's, and a board read's
    /// (0x824FBCA8 and its stages' callbacks: the boards kept, the next drop asked for; its end).
    fn answers(&mut self, p: &mut Parts<'_>) {
        if let Some(check) = self.boot_check.as_mut() {
            answer_check_connect(check, p.link);
        }
        for run in &mut self.ops {
            match &mut run.wait {
                Wait::Check(check) => answer_check_connect(check, p.link),
                Wait::ShortLogin(job) => job.answer(p.link),
                Wait::Boards { fetch, ended } if ended.is_none() => {
                    if let Some(end) = fetch.update(p.online, p.boards) {
                        self.notes.push(format!("the op's board read ended: {}", end.is_ok()));
                        *ended = Some(end.is_ok());
                    }
                }
                _ => {}
            }
        }
    }

    /// The OpProcessor's pass as far as the sign-in's ops go (`FMMetaManager_Update`'s 0x8241B960 at 0x823994C4; the
    /// level's start 0x8239A550 at 0x8239A598 while the level loads): the profile sign-in job's check (an op of its
    /// own, 0x824ACF5C → 0x8241BAE8), then each op in the order made, an ended one removed. A sub-op an op makes — the
    /// check (0x824AF898 → 0x824AF8A4 `bl 0x8241bae8`), the feed manager's sync (0x82451DD8 → 0x825091D8 on the
    /// manager's +0xA0C, the meta's OpProcessor: 0x82451E90) — is appended at the pass's tail and stepped in the same
    /// pass (0x8241B960 reads the node's next after each update); its callback (0x824AF348, 0x824AF400) dispatches the
    /// op's next step at once. The online manager's jobs are ticked in its update ([`SignIn::job_ticks`]).
    pub fn op_pass(&mut self, p: &mut Parts<'_>) {
        if let Some(check) = self.boot_check.as_mut()
            && let Some(result) = step_check(check, &mut self.hub, &mut self.drop_db, &mut self.store, &mut self.notes)
        {
            self.notes.push(format!("the sign-in job's check ended: {result} (0x824ACDD8: the job's state on)"));
            self.boot_check = None;
            self.boot_check_end = Some(result);
        }
        // the job list's pass (0x8241B960): each op in the order made, an ended one removed, then the sub-ops appended
        // in the pass in the order appended
        let mut ops = std::mem::take(&mut self.ops);
        let mut appended = VecDeque::new();
        for (k, run) in ops.iter_mut().enumerate() {
            run.appended = false;
            let requests = self.poll(run, p);
            self.perform(run, requests, p);
            if std::mem::take(&mut run.appended) {
                appended.push_back(k);
            }
            // the pass destroys an op whose update answered 2 at once (0x8241B960 → word +4): the destructor 0x824AFB28
            // writes UI 0x2E `dp_background_transition.transitionState` = 3 (0x824AFB48 `li r7,0x3`, 0x824AFB60 `li
            // r4,0x2e`, 0x824AFB6C `bl 0x8239FE40`; TU2 0x82478F88 the same at TU2 0x82478FAC…0x82478FD0), and 3.02's
            // then copies +0x66A to UI 0x1A8 (TU2 0x82478FDC…0x82478FEC), whatever the op's result
            if run.op.done {
                p.values.set_int(TRANSITION_STATE, 3);
                self.busy = Some(false);
                if p.head_to_head {
                    self.h2h_destroyed();
                }
            }
        }
        // (a sub-op's step only answers a callback, which makes no End: the op's update alone ends it)
        while let Some(k) = appended.pop_front() {
            let run = &mut ops[k];
            let requests = self.poll(run, p);
            self.perform(run, requests, p);
            if std::mem::take(&mut run.appended) {
                appended.push_back(k);
            }
        }
        ops.retain(|r| !r.op.done);
        self.ops = ops;
        self.notes.append(&mut self.hub.component.notes);
    }

    /// The login's view of this frame.
    fn ctx<'a>(hub: &'a mut Hub, p: &'a mut Parts<'_>) -> Ctx<'a> {
        Ctx {
            online: &mut *p.online,
            hub,
            link: p.link,
            account_known: p.own.is_some(),
            account_not_answered: p.account == crate::game::ridernet::Account::NotAnswered,
            account_suspended: p.account == crate::game::ridernet::Account::Suspended,
            port_popup: p.port_popup,
            // `XamUserCheckPrivilege` as the port answers it (`status::refresh_user`: held with a session)
            privilege: live_bit(p.link),
        }
    }

    /// 3.02's sign-in op destructor TU2 0x82478F88 copies the byte +0x66A to UI 0x1A8 whenever it runs, whatever the
    /// op's result: `li r4,0x1a8` (TU2 0x82478FDC), r5 = OnlineManager ([TU2 0x8388F1F0]) + 0x66A (TU2
    /// 0x82478FE4…0x82478FE8), the UI byte setter TU2 0x82391818 (TU2 0x82478FEC), which copies the byte as it is
    /// (`lbz` / `stb`, TU2 0x8239187C…0x82391888): 0xCD before any answer with `h2h_enabled`. The destructor also runs
    /// for each op still queued when the processor itself is destroyed (TU2 0x823F4F18): the port's processor lives as
    /// long as the game.
    fn h2h_destroyed(&mut self) {
        let HeadToHeadByte(byte) = self.h2h_byte;
        self.h2h_copy = Some(byte);
        self.notes.push(format!("TU2 0x82478F88: UI 0x1A8 = {byte:#04x} (OnlineManager+0x66A)"));
    }

    /// The login's controller waits for a suspension's popup not up yet.
    pub fn account_popup_wanted(&self) -> bool {
        self.hub.component.account_popup == super::login::AccountPopup::Wanted
    }

    /// A suspension's popup the login's controller asked for since the last call (it is up from now:
    /// [`Self::close_account_popup`] ends it).
    pub fn take_account_popup(&mut self) -> bool {
        let popup = &mut self.hub.component.account_popup;
        if *popup == super::login::AccountPopup::Wanted {
            *popup = super::login::AccountPopup::Up;
            return true;
        }
        false
    }

    /// The suspension's popup closed by its OK: the controller exits at its next step.
    pub fn close_account_popup(&mut self) {
        let popup = &mut self.hub.component.account_popup;
        if *popup == super::login::AccountPopup::Up {
            *popup = super::login::AccountPopup::Closed;
        }
    }

    /// The byte a destroyed op copied since the last call ([`Self::h2h_destroyed`]), for UI 0x1A8.
    pub fn take_h2h_copy(&mut self) -> Option<u8> {
        self.h2h_copy.take()
    }

    /// The busy icon's reason +0xA8 the ops' constructors and destructors left since the last call, the last one's
    /// ([`crate::game::fe::busy::BusyIcon::set_signing_in`]).
    pub fn take_busy(&mut self) -> Option<bool> {
        self.busy.take()
    }

    /// An op's job of the online manager's list ticked ([`SignIn::job_ticks`]): the callback's requests once it ended.
    fn tick(&mut self, run: &mut Running, p: &mut Parts<'_>, events: &[Event]) -> Option<Vec<Request>> {
        let i = self.inputs(p);
        match &mut run.wait {
            Wait::None | Wait::Sync(_) => None,
            Wait::Check(check) => {
                tick_check_connect(check, &mut self.hub, &mut self.connect, &mut self.notes);
                None
            }
            Wait::Login(controller) => {
                let mut cx = Self::ctx(&mut self.hub, p);
                match controller.update(&mut cx)? {
                    // Docs/architecture/ridernet-signin-op.md §4.1
                    // PORT(choice): the controller's login done (its `XboxLogin` and the account's read are the port's
                    // session and its account's ask, `login::Ctx::login_reply`; the flag's load or save ends it in
                    // state 0xD, 0x82532D4C / 0x82532DE8) ends with status 0 and its word +0x880 at the start value 1
                    // (0x8252CDBC), as the port's login runs none of the controller's handlers that write 2, 3 or 4
                    // (0x825364B4, 0x825316AC, 0x82531FE8, 0x82535874, 0x82536708).
                    0 => Some(run.op.on_login(0, 1, &i)),
                    status => Some(run.op.on_login(status, 0, &i)),
                }
            }
            Wait::ShortLogin(job) => {
                let mut cx = Self::ctx(&mut self.hub, p);
                let (end, asks) = job.update(&mut cx, events);
                self.connect |= asks.connect;
                end.map(|result| run.op.on_short_login(result, &i))
            }
            // the request's answer reaches the friends' cache (`fe::ridernet::friends::frame`), and its end the job's
            // state 2 (0x828AA198 → 0x828AA394…0x828AA398), which this tick completes (0x828AA3D8)
            Wait::Lists => (p.friends.sign_in_ended() || p.link == Link::SignedOut).then(|| run.op.on_lists(&i)),
            Wait::Boards { ended: Some(_), .. } => Some(run.op.on_boards(&i)),
            Wait::Boards { ended: None, .. } => None,
        }
    }

    /// An op's update in the OpProcessor's pass, or the step of the sub-op it waits for in its place (the op's update
    /// 0x824B1098 does nothing in the states it waits in).
    fn poll(&mut self, run: &mut Running, p: &mut Parts<'_>) -> Vec<Request> {
        let i = self.inputs(p);
        let requests = match &mut run.wait {
            Wait::None | Wait::Login(_) | Wait::ShortLogin(_) | Wait::Lists | Wait::Boards { .. } => {
                return run.op.update(&i);
            }
            Wait::Check(check) => {
                let (drop_db, store) = (&mut self.drop_db, &mut self.store);
                match step_check(check, &mut self.hub, drop_db, store, &mut self.notes) {
                    Some(result) => run.op.on_check(result, &i),
                    None => return Vec::new(),
                }
            }
            Wait::Sync(sync) => {
                let mut reader = Reader {
                    online: &mut *p.online,
                    own: p.own,
                    drops: p.known_drop,
                    profile: &mut *p.profile,
                    friends: &mut *p.friends,
                    boards: &mut *p.boards,
                    timed: p.timed_drop,
                    events: &mut *p.events,
                    store: crate::game::activity::equipment::Store {
                        inventory: &mut *p.store.inventory,
                        career: p.store.career,
                        now_ms: p.store.now_ms,
                    },
                    now: hub_clock(),
                };
                let end = sync.update(p.wall, &mut reader);
                self.notes.append(&mut sync.notes);
                match end {
                    Some(result) => {
                        self.notes.push(format!("the op's sync ended: {result:#x}"));
                        run.op.on_sync(&i)
                    }
                    None => return Vec::new(),
                }
            }
        };
        run.wait = Wait::None;
        requests
    }
}

impl SignIn {
    /// The requests performed in order, with what their answers ask for next.
    fn perform(&mut self, run: &mut Running, requests: Vec<Request>, p: &mut Parts<'_>) {
        let mut queue: VecDeque<Request> = requests.into();
        while let Some(request) = queue.pop_front() {
            let i = self.inputs(p);
            let next = match request {
                // Docs/architecture/ridernet-signin-op.md §4.1
                // PORT(choice): step 1's save-manager job (service 0xC03070CC, job 0x825077C0) shows Xbox Live's
                // sign-in UI (`XamShowSigninUI(1, 0)` at 0x825072C8 through 0x8287CF58); the port has a session there
                // (the Live bit) and only its connection is missing, which no sign-in UI mends, so the job ends as
                // when the UI does not open: status 1 (+0x2C, 0x825072C8), and 0x824AF2F8 makes the result 2.
                Request::SaveJob => run.op.on_save_job(1, &i),
                Request::Check(flags) => {
                    self.checks = self.checks.saturating_add(1);
                    run.wait = Wait::Check(Check::new(flags, self.checks == 1));
                    run.appended = true;
                    Vec::new()
                }
                Request::Login => {
                    run.wait = Wait::Login(Controller::default());
                    Vec::new()
                }
                Request::ShortLogin => {
                    run.wait = Wait::ShortLogin(EntitlementJob::default());
                    Vec::new()
                }
                Request::Entitlements => {
                    // 0x824B3428 over the port's DIME (no pass record): +0x0C = 1 with the configuration's key clear
                    self.licensed |= p.pass;
                    self.notes.push(format!("0x824B3428: the online pass byte {}", self.licensed));
                    Vec::new()
                }
                Request::Lists => {
                    p.friends.start_sign_in(p.online);
                    run.wait = Wait::Lists;
                    Vec::new()
                }
                Request::ListsTaken => {
                    self.notes.push("the cache's names rebuilt, the own name, the new-friend count cleared".into());
                    Vec::new()
                }
                Request::Boards { wait } => {
                    let entities = board_entities(&p.friends.lists, p.own);
                    match BoardFetch::start(p.online, p.explore_drops, &entities) {
                        Ok(fetch) if wait => {
                            run.wait = Wait::Boards { fetch, ended: None };
                            Vec::new()
                        }
                        Ok(fetch) => {
                            if let Some(old) = self.boards_running.replace(fetch) {
                                old.cancel(p.online);
                            }
                            Vec::new()
                        }
                        Err(_) if wait => run.op.on_boards(&i),
                        Err(_) => Vec::new(),
                    }
                }
                Request::Events => {
                    // 0x82414A68: the presentation "default" (0x8201C8A4) asked first, then the drops wanted
                    p.events.presentations.ask(p.online, crate::game::liveevents::cache::presentation::DEFAULT);
                    p.events.want(p.explore_drops.iter().copied());
                    self.notes.push(format!("0x82414A48: {} drops want a public event", p.explore_drops.len()));
                    Vec::new()
                }
                Request::Sync => {
                    // step 9 (0x824AF968): the feed manager's sync 0x82451DD8; 3.02's TU2 0x82478DC0 then has the
                    // manager clear its game updates and send command 18 (TU2 0x82478E40 `bl 0x8241A780`) before the
                    // step answers, so the request goes out in the sync's frame whatever the sync's end
                    run.wait = Wait::Sync(Box::new(SyncOp::start(p.wall)));
                    run.appended = true;
                    if p.head_to_head {
                        p.wall.request_game_updates(p.online, p.locale);
                    }
                    Vec::new()
                }
                Request::End { result } => {
                    if p.server_activity.is_none() {
                        *p.server_activity = Some(ServerActivity::subscribe(p.notifications));
                        self.notes.push("0x82460850(+0x2C, 1): the feed manager's functor installed".into());
                    }
                    self.notes.push(format!("the online sign-in op ended ({:?}): result {result}", run.creator));
                    // (the feed's end 0x8245F3E0 reads no result and writes no text)
                    let text = (result != 0 && run.creator != Creator::Feed)
                        .then(|| super::failure_text(result, i.xam, p.values.bool(EA_SERVER_NOT_AVAILABLE)));
                    if !run.creator.keeps_each_end() {
                        self.ended.retain(|(c, _)| *c != run.creator);
                    }
                    self.ended.push_back((run.creator, End { result, text }));
                    Vec::new()
                }
                // not made by the port's inputs: the store byte is clear, and the login's word is 1 (so +0x4C is clear)
                Request::StoreMessage | Request::PassMessage => {
                    self.notes.push(format!("the online sign-in op asked for {request:?}"));
                    Vec::new()
                }
            };
            queue.extend(next);
        }
    }
}

type LiveEvents = crate::game::liveevents::LiveEvents;
type FrontEnd = crate::game::fe::FrontEnd;
type Localization = crate::game::loc::Localization;

/// What [`game_frame`] steps: the live event manager, the front end, the game's RiderNet, the UI values and the strings.
pub struct FrameParts<'a> {
    pub live: &'a mut LiveEvents,
    pub fe: &'a mut FrontEnd,
    pub ridernet: &'a mut dyn crate::game::ridernet::RiderNet,
    pub values: &'a mut UiValues,
    pub loc: &'a mut Localization,
}

/// What the online parts run over: the game (`GameUi`, whose FE update runs each part in its place: `fe_update`), or a
/// driver's or a test's front end ([`game_frame`]).
pub trait FrameHost {
    /// The parts, `None` without a front end (the HUD-only tools run no online part).
    fn parts(&mut self) -> Option<FrameParts<'_>>;
    /// After each part's answers to the front end, before its messages are taken: the game's are the heat's rider XP
    /// (`GameUi::live_heat_xp`) and the manager's posts to the front end in their order (`GameUi::live_posts`).
    fn posts(&mut self);
}

/// The online parts of one FE update in their order, for a driver without the FE update (`dt` s): the level messages
/// the front end posted ([`level_messages`]), the manager's clock, the online manager's update ([`online_update`]), the
/// OpProcessor's pass ([`op_processor_pass`]) and the live events' cache tick with its listeners ([`cache_tick`]), each
/// followed by the manager's answers to the front end, the host's posts (0x8263B930 calls each listener inside the
/// post, so they come right after the answers that queued them: [`FrameHost::posts`]) and its messages taken
/// ([`take_messages`]). `GameUi::fe_update` runs each part in its place in the FE update, with the game as the host.
pub fn game_frame(host: &mut dyn FrameHost, dt: f32) {
    let Some(p) = host.parts() else { return };
    level_messages(p.live, p.fe, p.ridernet, p.values, p.loc);
    p.live.advance(dt);
    online_update(p.live, p.fe, p.ridernet, p.values, p.loc, dt);
    part_out(host);
    let Some(p) = host.parts() else { return };
    op_processor_pass(p.live, p.fe, p.ridernet, p.values, p.loc, dt);
    part_out(host);
    let Some(p) = host.parts() else { return };
    cache_tick(p.live, p.fe, p.ridernet, p.values, p.loc, dt);
    part_out(host);
}

/// What follows each online part, as the console's listeners run inside each post: the manager's answers to the front
/// end ([`crate::game::liveevents::front::answers`]), the host's posts ([`FrameHost::posts`]), then its messages taken
/// ([`take_messages`]).
fn part_out(host: &mut dyn FrameHost) {
    if let Some(p) = host.parts() {
        crate::game::liveevents::front::answers(p.live, p.fe, p.ridernet, p.values, p.loc);
    }
    host.posts();
    if let Some(p) = host.parts() {
        take_messages(p.live, p.fe, p.ridernet.online(), p.loc);
    }
}

/// [`game_frame`] over a test's front end, which has no views for the posts' actions: the posts stay in
/// [`crate::game::fe::FrontEnd::live_posts`] (their delivery is the game's, whose tests run `GameUi` as the host).
#[cfg(test)]
pub(crate) fn test_frame(
    live: &mut LiveEvents,
    fe: &mut FrontEnd,
    ridernet: &mut dyn crate::game::ridernet::RiderNet,
    values: &mut UiValues,
    loc: &mut Localization,
    dt: f32,
) {
    struct Viewless<'a>(FrameParts<'a>);
    impl FrameHost for Viewless<'_> {
        fn parts(&mut self) -> Option<FrameParts<'_>> {
            let p = &mut self.0;
            Some(FrameParts {
                live: &mut *p.live,
                fe: &mut *p.fe,
                ridernet: &mut *p.ridernet,
                values: &mut *p.values,
                loc: &mut *p.loc,
            })
        }
        fn posts(&mut self) {}
    }
    game_frame(&mut Viewless(FrameParts { live, fe, ridernet, values, loc }), dt);
}

/// The level message 0xB0E2239A the front end posted (a restart's 2, a quit's 5: `fe::pause::game_restart`,
/// `fe::flow::game_quit`, `fe::flow::leave_level`) to the live event manager's handler 0x824285C0. The post is
/// immediate (0x8263B930 on 0x8391B984, e.g. 0x824048CC), so the handler runs inside the FE manager's call; the host
/// runs it right after the part that made the call (`GameUi::manager_calls`).
pub fn level_messages(
    live: &mut LiveEvents,
    fe: &mut FrontEnd,
    ridernet: &mut dyn crate::game::ridernet::RiderNet,
    values: &mut UiValues,
    loc: &mut Localization,
) {
    let states = std::mem::take(&mut fe.level_messages);
    if states.is_empty() {
        return;
    }
    crate::game::liveevents::front::with_parts(fe, ridernet, values, loc, |p| {
        for state in states {
            live.gameplay_state(p, state);
        }
    });
}

/// The online manager's update (`r03c-online-manager.md` §2; `dt` s, the FE update's: the frame states pass their
/// step's f31 as f1, 0x823D50A4 / 0x823D5EBC / 0x823D3044 / 0x823D2F40, which 0x8289C178 hands its job list at
/// 0x8289C1A0): step 1, the state ring's changes to the receivers in order (0x828A7BB0); step 2, its job list +0x678
/// (0x8289BF50: BigWorld's sessions, [`crate::game::liveevents::bigworld::BigWorld::frame`], the Locker's
/// `setOwnerGroup` requests an ended results object left, 0x828A1A40 → 0x8289D258, and the sign-in's jobs,
/// [`SignIn::job_ticks`], with the service's check a connect job's start asked for); then the hub's pump (0x82FA66B0):
/// the client configuration's answer ([`crate::game::ridernet::RiderNet::store_client_config`]), the sign-in's part
/// ([`SignIn::pump`]), the record's wall posts and the live events' to their answers
/// ([`crate::game::liveevents::LiveEvents::online_update`]).
pub fn online_update(
    live: &mut LiveEvents,
    fe: &mut FrontEnd,
    ridernet: &mut dyn crate::game::ridernet::RiderNet,
    values: &mut UiValues,
    loc: &mut Localization,
    dt: f32,
) {
    let link = ridernet.link();
    let posted = fe.signin.post();
    deliver(live, fe, ridernet, values, loc, link, posted);
    let mut log = Vec::new();
    // the configuration's `bigworld_enabled` (+0x66A, which step 1's reset 0x8289BE38 clears) and the game setup's
    // gear bits, as BigWorld's hooks read them
    live.bigworld_enabled = ridernet.client_config().and_then(|c| c.bigworld_enabled).unwrap_or(false);
    live.bigworld.gear = fe.launch.as_ref().map_or(0, |l| crate::game::liveevents::bigworld::gear_bits(&l.setup));
    let rider = values.int(crate::game::fe::setup::CHARACTER_KEY).cast_unsigned();
    let (level, _) = crate::game::fe::inventory::Inventory::rider_level(&fe.career, &fe.profile, rider);
    live.bigworld.level = u8::try_from(level + 1).unwrap_or(0);
    // BigWorld's sessions (jobs of the list, run before the hub's pump hands over the answers the live events read)
    // with the users the UserManager told since the last update, and the ghost manager's owner pass
    let told = std::mem::take(&mut fe.friends.told);
    live.bigworld.frame(ridernet, &fe.friends, &told, dt);
    log.append(&mut live.bigworld.notes);
    fe.locker.retain_mut(|group| {
        group.update(ridernet.online());
        group.failed().is_none()
    });
    with_signin(live, fe, ridernet, values, loc, |signin, parts| signin.job_ticks(parts));
    // a connect job's first tick starts the connection at once, before the pump (0x828A8DF4 `bl 0x8289bd70` →
    // 0x82C5A420), whose link the pump then reads
    if fe.signin.take_connect() {
        ridernet.connect();
    }
    // The pump hands over the configuration's answer (0x8289C1E0; TU2 0x8286BBD8). It is here, after step 1, and not
    // where the answer arrives: each state of the connection below 4 that step 1 posts resets the configuration
    // (0x8289BF00). On the console the answer always came after them, because the request itself goes out only at hub
    // state 9 (the connect job's notify 0x828A8E60 … 0x828A8E68, TU2 0x82878AF0 … 0x82878AF8), a change that is posted
    // as 4. In the port one request is the connection and the configuration, so its answer can be here while 1, 2 and 3
    // still wait in the ring (an answer within one FE update of the check, or an online manager that did not run while
    // the level loaded).
    ridernet.store_client_config();
    with_signin(live, fe, ridernet, values, loc, |signin, parts| signin.pump(parts));
    fe.record_posts.retain_mut(|post| {
        post.update(ridernet.online());
        let Some(end) = post.end() else { return true };
        log.push(format!("0x824534E8: the record's wall post ended: {end:?}"));
        false
    });
    crate::game::liveevents::front::with_parts(fe, ridernet, values, loc, |p| live.online_update(p));
    log.append(&mut fe.signin.notes);
    for note in log {
        fe.note(note);
    }
}

/// The OpProcessor's pass as far as the online ops go (`FMMetaManager_Update`'s 0x8241B960 at 0x823994C4, the level's
/// start 0x8239A550's at 0x8239A598 while the level loads; `GameUi::fe_update` runs this in the head's place): the
/// results object (an op of the processor: 0x82482738 queues it, 0x824829CC → 0x8241BAE8 on the processor its service
/// 0xC666D625 gives; its update 0x8251DD08), the restart's and the leaving's branch-0 coordinators (the same queue,
/// 0x82517790 each) and the sign-in's ops ([`SignIn::op_pass`]) with what they leave: the busy icon's reason, the
/// drop database's rebuild, the store manager's writes. Then the port's session change.
pub fn op_processor_pass(
    live: &mut LiveEvents,
    fe: &mut FrontEnd,
    ridernet: &mut dyn crate::game::ridernet::RiderNet,
    values: &mut UiValues,
    loc: &mut Localization,
    dt: f32,
) {
    let mut log = Vec::new();
    let link = ridernet.link();
    let notifications = ridernet.notifications().clone();
    let me = ridernet.me().cloned();
    if let Some(run) = fe.results_run.as_mut()
        && let Some(outcome) = run.update(ridernet.online(), &notifications, live_bit(link), fe.signin.status(), dt)
    {
        log.append(&mut run.notes);
        let (_, status, result) = run.ended.unwrap_or_default();
        fe.locker.extend(run.locker.take());
        // 0x8251DD08 → 0x8251AA48 on the report's result: on 0 for a run that beat the board, the wall post, the feed
        // item, the board entry and the stat 0x17, with the passed rows +0x128 of 0x8251C048
        if let Some(result) = result {
            let parts = crate::game::records::posts::Parts {
                online: ridernet.online(),
                me: me.as_ref().map(|u| u.id),
                now: hub_clock(),
                feed: &mut fe.feed,
                boards: &mut fe.boards,
                profile: &mut fe.profile,
                friends: &fe.friends,
            };
            if let Some(post) = crate::game::records::posts::on_result(result, &run.report, &run.passed, parts) {
                log.push(format!("0x8251AA48: the record posted ({} passed row(s))", run.passed.len()));
                fe.record_posts.push(post);
            }
        }
        log.push(format!(
            "the results object ended: outcome {outcome}, the task's status {status}, the report's result {result:?}"
        ));
        let mode = run.mode;
        fe.results_run = None;
        // the object's state 2: 0x8247C180 with its outcome, made online or offline (0x8251DD08 → 0x8241B918)
        let once = fe.hub_logged_in_once;
        log.push(crate::game::fe::flow::upload_ended(values, outcome, live_bit(link), once));
        crate::game::records::restart::results_ended(fe, mode, outcome);
    } else if let Some(run) = fe.results_run.as_mut() {
        log.append(&mut run.notes);
    }
    let state = fe.signin.status();
    crate::game::records::restart::frame(fe, ridernet.online(), state, &mut log);
    with_signin(live, fe, ridernet, values, loc, |signin, parts| signin.op_pass(parts));
    // the byte as the setter TU2 0x82391818 stores it (0xCD stays 0xCD): its one reader, the create list's
    // head-to-head row, tests it != 0 (TU2 0x825B42A0…0x825B42A8, `custom_list::build`)
    if let Some(byte) = fe.signin.take_h2h_copy() {
        values.set_int(crate::game::liveevents::ui::IS_HEAD_TO_HEAD_ENABLED, i32::from(byte));
    }
    if let Some(on) = fe.signin.take_busy() {
        fe.busy.set_signing_in(values, loc, on);
    }
    if fe.signin.take_drop_db() {
        crate::game::drop_db::check_rebuild(fe, &live.cache);
    }
    // (the pass's own changes, the pump's and the login's, wait in the ring for the next online manager's update)
    let changed = fe.signin.session_changed(link);
    if changed {
        // Docs/architecture/ridernet-glue.md §5.1
        // PORT(choice): the port's session starting or ending (a sign-in from the game, the launcher's sign-out,
        // another account) runs 0x82393A18 for UI 0x229's user, as the user's Xbox Live sign-in information changed; on
        // the console a profile's sign-out was the system's, which restarted the game.
        super::status::refresh_user(fe, values, link);
    }
    // the same change as DIME's pump polls it (XN_SYS_SIGNINCHANGED: USER_CHANGED_EVENT and its pass), and the link
    let mut store = crate::game::economy::Cx::of(values, &*ridernet, loc);
    crate::game::economy::session(fe, &live.cache, &mut store, link, changed);
    // what this pass's checks did to the store manager, in their order
    for write in fe.signin.take_store() {
        match write {
            check::Store::Load => crate::game::economy::load(fe, &live.cache, &mut store, live_bit(link)),
            check::Store::LoadDue => fe.economy.load_due = true,
            check::Store::DlcArmed => {
                fe.economy.dlc_armed = true;
                fe.note("the check's DLC callback 0x824AE7D0: store +0x50 set (0x824AE7DC)");
            }
        }
    }
    log.append(&mut fe.signin.notes);
    for note in log {
        fe.note(note);
    }
}

/// 0x82383528's cache tick (`dt` s; the front end's, the startup and the loading states, after `FMMetaManager_Update`)
/// with the listeners its posts call inside them: the expired events' 0x8241CBF0, the activity manager's 0x82459570
/// and the globe entity's 0x824F16F8 on its `DataChanged` (0x7DEE556B, posted at once at 0x82418030: the main menu's
/// sponsored events, the drop database's rebuild and its unlock pass, [`crate::game::liveevents::front::cache_tick`]).
pub fn cache_tick(
    live: &mut LiveEvents,
    fe: &mut FrontEnd,
    ridernet: &mut dyn crate::game::ridernet::RiderNet,
    values: &mut UiValues,
    loc: &mut Localization,
    dt: f32,
) {
    if crate::game::liveevents::front::cache_tick(live, fe, ridernet, values, loc, dt).is_some() {
        fe.note("0x7DEE556B → 0x824F16F8: the drop database rebuilt (0x824A0C98), 0x82578260");
    }
}

/// The manager's messages taken after its answers reached the front end: each save counted for the save library,
/// each bracket's fall noted, the ride's handed to the level, then the cache's calls into the activity manager in the
/// messages' order (0x824541E8 for a bracket's fall, the gone event's walk with `online` for a refused `queryEvent`,
/// and the port's removal of a withdrawn event's notifications); the manager's +0x3F0 mirrored for the commit's poll.
pub fn take_messages(live: &mut LiveEvents, fe: &mut FrontEnd, online: &mut dyn Online, loc: &mut Localization) {
    use crate::game::liveevents::Message;
    fe.live_request = live.request_state();
    let mut log = Vec::new();
    let mut calls = Vec::new();
    for message in live.messages.drain(..) {
        if matches!(message, Message::Save) {
            fe.live_event_saves = fe.live_event_saves.saturating_add(1);
        }
        if matches!(message, Message::BracketFell { .. } | Message::EventGone { .. } | Message::EventRemoved { .. }) {
            calls.push(message.clone());
        }
        log.push(format!("live events: {message:?}"));
        if message.reaches_ride() {
            fe.live_ride.push(message);
        }
    }
    log.append(&mut live.notes);
    for call in calls {
        match call {
            // the cache's 0x824541E8 calls (0x824173A0)
            Message::BracketFell { event, to, .. } => crate::game::fe::notify::post_bracket(fe, loc, event.get(), to),
            // 0x82416B60's walk (0x82416C7C; TU2 0x823F00B8)
            Message::EventGone { event } => {
                let notes = crate::game::fe::notify::event_gone(
                    &mut fe.notifications,
                    &mut fe.feed,
                    online,
                    live.executable,
                    event,
                );
                log.extend(notes);
            }
            Message::EventRemoved { event } => {
                log.extend(crate::game::fe::notify::event_removed(&mut fe.notifications, event));
            }
            _ => {}
        }
    }
    log.append(&mut fe.signin.notes);
    log.append(&mut fe.feed.notes);
    for note in log {
        fe.note(note);
    }
}

/// `f` with the sign-in and its view of the game: the front end's friends, boards, wall, functor, profile and store,
/// the live events' cache, and what RiderNet holds at the call.
fn with_signin<R>(
    live: &mut LiveEvents,
    fe: &mut FrontEnd,
    ridernet: &mut dyn crate::game::ridernet::RiderNet,
    values: &mut UiValues,
    loc: &Localization,
    f: impl FnOnce(&mut SignIn, &mut Parts<'_>) -> R,
) -> R {
    let mut explore_drops: Vec<DropKey> = fe
        .career
        .events
        .iter()
        .filter(|e| e.drop_type == ssx_assets::career::DropType::Explore && e.drop != 0)
        .map(|e| DropKey(e.key))
        .collect();
    explore_drops.sort();
    explore_drops.dedup();
    let link = ridernet.link();
    let account = ridernet.account();
    let pass = crate::game::activity::online_pass(ridernet.client_config());
    let h2h_enabled = ridernet.client_config().and_then(|c| c.h2h_enabled);
    let me = ridernet.me().cloned();
    let notifications = ridernet.notifications().clone();
    let career = &fe.career;
    let known_drop = |d: DropKey| career.event(d.0).is_some_and(|e| e.drop != 0);
    let timed_drop = |d: DropKey| career.event(d.0).is_some_and(|e| matches!(e.event_type, 5..=7));
    let port_popup = fe.ava.hub.on;
    let mut parts = Parts {
        online: ridernet.online(),
        link,
        pass,
        head_to_head: live.executable.runs_head_to_head(),
        h2h_enabled,
        locale: crate::game::locale::online_locale(loc.language),
        friends: &mut fe.friends,
        boards: &mut fe.boards,
        wall: &mut fe.feed,
        events: &mut live.cache,
        notifications: &notifications,
        server_activity: &mut fe.server_activity,
        explore_drops: &explore_drops,
        own: me.as_ref().map(|u| u.id),
        account,
        port_popup,
        profile: &mut fe.profile,
        known_drop: &known_drop,
        timed_drop: &timed_drop,
        values,
        store: crate::game::activity::equipment::Store {
            inventory: &mut fe.equipment.inv,
            career,
            now_ms: (fe.time * 1000.0) as i64,
        },
    };
    f(&mut fe.signin, &mut parts)
}

/// The online parts in their places in the FE update (`GameUi::fe_update`; `r06a-x23-frame-update-order.md` §1.2,
/// §1.3), each followed by the manager's answers and posts to the front end and its messages taken
/// ([`GameUi::live_out`]).
impl crate::game::GameUi {
    /// The level messages the front end posted since the last call ([`level_messages`]).
    pub(crate) fn live_level_messages(&mut self) {
        let Some(fe) = self.fe.as_mut() else { return };
        level_messages(&mut self.live_events, fe, self.ridernet.get(), &mut self.values, &mut self.loc);
    }

    /// The online manager's update ([`online_update`]; `dt` s: the FE update's): in the front end's state at 0x823D50AC
    /// (0x823CE998, before `FMMetaManager_Update`), in the startup state at 0x823D5EC4, in the level's at 0x823D3058
    /// (`FMOnline`'s slot +0x14) — while the level loads at 0x823D2F54, after the FE manager's update —; the loading
    /// state has none (its load thread's 0x823CE9B0 → 0x8289BD60 only clears +0x6B4).
    pub(crate) fn online_manager_update(&mut self, dt: f64) {
        let Some(fe) = self.fe.as_mut() else { return };
        let (live, values, loc) = (&mut self.live_events, &mut self.values, &mut self.loc);
        online_update(live, fe, self.ridernet.get(), values, loc, dt as f32);
        self.live_out();
    }

    /// The OpProcessor's pass's online ops ([`op_processor_pass`]), in every frame state (`dt` s: the FE update's).
    pub(crate) fn op_processor_pass(&mut self, dt: f64) {
        let Some(fe) = self.fe.as_mut() else { return };
        let (live, values, loc) = (&mut self.live_events, &mut self.values, &mut self.loc);
        op_processor_pass(live, fe, self.ridernet.get(), values, loc, dt as f32);
        self.live_out();
    }

    /// 0x82383528's cache tick ([`cache_tick`]; `dt` s: the FE update's), in the front end's, the startup and the
    /// loading states.
    pub(crate) fn cache_tick(&mut self, dt: f64) {
        let Some(fe) = self.fe.as_mut() else { return };
        cache_tick(&mut self.live_events, fe, self.ridernet.get(), &mut self.values, &mut self.loc, dt as f32);
        self.live_out();
    }

    /// The manager's posts of a part, as the console's listeners run inside each post ([`part_out`] with the game as
    /// its host: its answers to the front end, 3.02's heat results' rider XP and the posts the front end's environment
    /// takes, `GameUi`'s `FrameHost::posts`, then its messages taken).
    fn live_out(&mut self) {
        part_out(self);
    }
}

/// `StateChangedMsg@Online` (0x53D8507F) to its receivers in the order of their registration (§4 of
/// `Docs/research/ridernet/r03c-online-manager.md`): the FE manager's 0x82393E30 (with the live-event manager's
/// 0x8241C200 and the GeoCache's 0x824490C8 it reaches, `status::state_changed`), the activity manager's 0x82451D10,
/// the StoreManager's 0x8249BE10, and the online manager's own 0x8289BED0 (its +0x6B0 already kept by the post).
fn deliver(
    live: &mut crate::game::liveevents::LiveEvents,
    fe: &mut crate::game::fe::FrontEnd,
    ridernet: &mut dyn crate::game::ridernet::RiderNet,
    values: &mut UiValues,
    loc: &mut crate::game::loc::Localization,
    link: Link,
    posted: Vec<(StateChanged, Received)>,
) {
    for (message, received) in posted {
        fe.note(format!("StateChangedMsg@Online {message:?}"));
        let (status, previous) = (message.new, message.previous);
        fe.hub_status = status;
        let change = super::status::Change { status, previous, link, values: &mut *values, loc: &mut *loc };
        super::status::state_changed(fe, live, change);
        fe.feed.state_changed(status);
        fe.economy.state_changed(status);
        if received.reset_config {
            // 0x8289BF00 `bl 0x8289be38`: the client configuration back to the game's defaults
            ridernet.reset_client_config(status);
        }
        if received.crossed_2 {
            // 0x8289A1B0 on the content manager +0x69C: its requests in state 3 set to 4. The port's content manager
            // has no requests: the gamer pictures are the image library's (`crate::game::gamerpic`), none remote.
            fe.note("0x8289BED0: the state crossed 2 (0x8289A1B0: no content requests in the port)");
        }
    }
}

/// `FUN_824ACBD8` as the port reads it (`SignIn::inputs`' queries): set while the port holds a RiderNet session.
pub fn live_bit(link: Link) -> bool {
    link != Link::SignedOut
}

/// `FUN_82BEDA70(hub)`: seconds on the hub's clock.
// Docs/architecture/ridernet-signin-op.md §4.3
// PORT(choice): the hub's clock is the PC's clock in UNIX seconds (saturated to the word), the base the port's
// service writes its times in (an event's `ENDT`, a post's `TIME`); the console's hub kept Blaze's server time.
pub fn hub_clock() -> u32 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    u32::try_from(secs).unwrap_or(u32::MAX)
}
