//! The front end's calls into the live event manager and the manager's answers to the front end, the way the
//! console's FE handlers reach the game mode 3 object (`FMMetaManager` +0xF40 + 3 · 4 through 0x823833A8, or +0xF4C):
//! the globe's selection (the node handler 0x8238B320 → slot +0x24 0x82429400), the join (`FEJoinCurrentEventMessage`
//! 0x430CBFC1 → 0x82383B60 → 0x8242B580) and its result (0xBA9B5B6D → 0x82407B50 → `A_LiveEventJoinResult`), the
//! level's setup (0x823953F8 → slot +0x38 0x82425898) and its commit's poll (0x82393940 → slot +0x3C 0x8241C038), the
//! manager's listener 0x82428790 of each event info the cache takes (0x82417058 through +0x9C3DC), the race start
//! (0x82399DA8 → slot +0x0C 0x8241D4B0) and the level start's slots +0x2C / +0x30 (0x8239A550).
// Docs/architecture/ridernet-gameevents.md §8

use super::drops::FeDrops;
use super::screen::{FeRecords, Screen, Selection};
use super::{LiveEvents, Message, Parts};
use crate::game::fe::{FeEnv, FrontEnd};
use crate::game::loc::Localization;
use crate::game::ridernet::RiderNet;
use crate::game::values::UiValues;

/// Whether the results message's handlers make a results object (`FUN_8247D860` → 0x8251B520, whose `Results_Process`
/// and upload end follow): not in game mode 3, whose handlers are the live event manager's 0x8242EB80 / 0x8242EE98
/// ([`crate::game::GameUi::live_results`]); its upload's end is the manager's post (0x8242AFB0 clears UI 0x1B2,
/// 0x8242EB80 / 0x8242EE98 set 0x1B2 / 0x1B3 for a result that does not beat the best, the post's answer 0x82425C68
/// otherwise).
pub fn makes_results_object(fe: Option<&FrontEnd>) -> bool {
    fe.is_none_or(|f| f.game_mode != 3)
}

/// What the front end asks of the manager ([`FrontEnd::live_calls`]), handed over right after the FE update that asked
/// ([`calls`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    /// The node handler 0x8238B320 in game mode 3 (its (g), `0x8238BA54`…`0x8238BA70`): slot +0x24 with the globe's
    /// selection (`GlobeSelectionData`, FE+0xFB4 / +0xFB8).
    Select(Selection),
    /// `FEJoinCurrentEventMessage` (0x430CBFC1) → 0x82383B60 in game mode 3 (`0x82383B74`…`0x82383B94`): 0x8242B580.
    Join,
    /// The level's setup 0x823953F8 (`0x82395460`…`0x82395468`): slot +0x38 with FE+0xFB8.
    Enter,
    /// The FE manager's event 4 (0x82406AA0): message 0x5DCDE280 with the creator's payload, whose listener is the
    /// manager's 0x8242B098 (registered by 0x8242F360 in every game mode; the id getter 0x824072E8).
    Create(super::create::Definition),
    /// The FE update's mode slot +0x48 (0x82399330: `0x823995A8`…`0x823995B8`), asked while FE+0x1FCE is clear
    /// (`0x8239954C`…`0x82399554`) in game mode 3: the manager's 0x8242C148 ([`LiveEvents::meta_update`]).
    MetaUpdate,
    /// A notification the front end posted on `[0x8391B984]`, with whether the game mode was 3 then
    /// ([`super::disconnect::post`]).
    Post(super::disconnect::FeNotification, bool),
    /// A notification the front end queued for `[0x8391B98C]` ([`super::disconnect::queue`]).
    Queued(super::disconnect::FeNotification),
    /// The level message 0xB0E2239A's call of the current game mode's slot +0x10 (`leaving` false: a restart,
    /// 0x82390F98) or +0x14 (true: the level left, 0x82391264) in game mode 3: the disc's manager has the empty
    /// 0x82437340 in both, 3.02's the heat's quits (TU2 0x823F5E38 / TU2 0x823F5E50, [`LiveEvents::heat_mode_slot`]).
    ModeSlot { leaving: bool },
    /// 3.02's `gameactions` provider (TU2 0x825C06B8) for `A_GameHeadToHeadReadyUpToggle`: message 0x7BB4A1D7 (TU2
    /// 0x825C0C14), whose handler 3.02's manager registers (TU2 0x823F5EA0, [`LiveEvents::heat_ready_toggle`]).
    ReadyUpToggle,
    /// `FERepostResultsMessage` {3, drop} → 0x82383AB8 (`0x82383AF4`…`0x82383B1C`): 0x824291F0 with the Global Events
    /// object (FE+0xF4C) and the message's drop key, the results' repost dialog confirmed
    /// ([`crate::game::fe::raceresults::confirm`]).
    Repost(u32),
    /// The cache's handler 0x82417058 calling the manager's listener 0x82428790 (through +0x9C3DC, `0x824170D0`…
    /// `0x82417108`) for an event info that came after a post of the same frame still to be delivered
    /// ([`Post::Info`]): run when that post's listener is done, as the console's ran after the post returned.
    Listener { event: ssx_ridernet_proto::liveevents::EventId, drop: u32 },
    /// The create's answer 0x8242A300 going on after its node message's post returned (`0x8242A5A0`…`0x8242A5E4`): the
    /// fee from the record the node handler's selection copied ([`Post::CreateFee`], [`LiveEvents::create_fee`]).
    CreateFee,
}

/// A post of the manager whose listeners are the front end's ([`FrontEnd::live_posts`]), in the order the manager posted
/// them. The console's post 0x8263B930 with no deferral (r6 = 0, `0x8263B948`) calls every listener of the id inside
/// itself: at once while the dispatcher's +0x98 / +0x99 are clear (`0x8263BA18`…`0x8263BA54` → the `bctrl` at
/// `0x8263BB10`), else from the list it copied, after its lock, before it returns (`0x8263BB58`…`0x8263BB90`). The
/// create's answer 0x8242A300 posts three on the dispatcher at 0x8391B984: the filled entry from the fill inside the
/// insert (0x82416A70 at `0x8242A55C` → 0x824160E0, `0x82416370`), the created node (0x82412700 at `0x8242A59C`, its
/// `b 0x8263B930` at `0x82412718`), the fee taken from the bank (`0x8242A5A0`…`0x8242A5E4`, the manager's own after
/// the node's post returned: [`Post::CreateFee`]), then the result (0x8243A6F0 at `0x8242A624`, `0x8243A728`). The
/// join's answer 0x82429FC8 posts its result last, on the same dispatcher (0x8243B320 at `0x8242A2E8`, `0x8243B358`),
/// and returns. The FE router's screen action goes on the same way: 0x82407468 posts 0xAC100001 (`0x82407528`, r6 =
/// 0) to 0x82F9E2B8, whose 0x82F9D480 (`0x82F9E388`) calls the newest provider that registered the name
/// (`0x82F9D4E8`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Post {
    /// 0x481D9669 {`TRCK`, `EID`} → the FE router's 0x82407CE8: `A_TrackGlobalEventInfoChanged` with the `TRCK`
    /// (`0x82407D34 bl 0x82407468`).
    EntryFilled(ssx_ridernet_proto::DropKey),
    /// 0xA053F399 {the entry's drop key, `EID`} (0x82417058 at `0x82417140`, 0x82417160 at `0x82417368`) → its one
    /// receiver, the FE router's 0x82407D50 (registered by 0x8240CA68 at `0x8240CD2C`): `A_TrackGlobalEventInfoChanged`
    /// with the payload's first word (`0x82407D7C lwz r4,0x0(r31)`, `0x82407D9C bl 0x82407468`); the event id is not
    /// read.
    EntryChanged(u32),
    /// Not a post: the listener call of an event info ([`Message::InfoUpdated`]) that came after a post of the same
    /// frame, kept in its place behind it. Its delivery hands it to the manager ([`Call::Listener`]).
    Info { event: ssx_ridernet_proto::liveevents::EventId, drop: u32 },
    /// 0xDB93F5D1 `SelectedGlobeNodeMessage` {3, the created entry's drop} → the node handler 0x8238B320, which calls the
    /// manager's slot +0x24 inside itself (`0x8238BA54`…`0x8238BA70`).
    Node(u32),
    /// Not a post: the create's fee ([`Message::CreateFee`]) kept in its place behind the node's post, so the record
    /// it reads is the one the node handler's selection copied. Its delivery hands it to the manager
    /// ([`Call::CreateFee`]).
    CreateFee,
    /// 0x5D5875E2 {code} → the FE router's 0x824079F0 ([`create_result`]).
    CreateResult(i32),
    /// 0xBA9B5B6D {code} → the FE router's 0x82407B50 ([`join_result`]).
    JoinResult(i32),
    /// The port's: the event of the ride was removed by the service ([`LiveEvents::removed_notice`]) → its message and
    /// the ride's end ([`event_removed`]).
    EventRemoved,
}

/// The port's message that the ride's event was removed (`popups/ava_event_removed.pop`), raised on the `Gameplay`
/// state of the port's nav overlay (`nav/overlay.json`).
pub const REMOVED_MESSAGE: &str = "ava_event_removed";
/// The gameplay's quit for a disconnection (`ssxgame.nav`'s `Gameplay`: to `QuitStaging`), which the message's OK
/// invokes.
pub const QUIT_FOR_DISCONNECTION: &str = "go_to_quit_stage_for_disconnection";

/// Runs `f` with the manager's [`Screen`] over the front end (its inventory, made when it has none, as the console's
/// `EquipmentManager` at FE+0xF8C always exists).
pub fn with_screen<R>(
    fe: &mut FrontEnd,
    rn: &mut dyn RiderNet,
    values: &mut UiValues,
    loc: &mut Localization,
    f: impl FnOnce(&mut Screen<'_>) -> R,
) -> R {
    let notifications = rn.notifications().clone();
    let mut inv =
        fe.equipment.inv.take().unwrap_or_else(|| Box::new(crate::game::fe::inventory::Inventory::new(&fe.career)));
    let out = {
        let (career, quick, class) = (&fe.career, &fe.quick_track.made, &fe.ui_drops);
        let records = FeRecords { career, quick, class };
        let mut s = Screen {
            values,
            loc,
            drops: &records,
            career,
            online: rn.online(),
            notifications: &notifications,
            names: &fe.friends.names,
            gear_mask: &mut inv.gear_mask,
            level_limit: &mut inv.level_limit,
        };
        f(&mut s)
    };
    fe.equipment.inv = Some(inv);
    out
}

/// Runs `f` with the manager's [`Parts`] over the front end.
pub fn with_parts<R>(
    fe: &mut FrontEnd,
    rn: &mut dyn RiderNet,
    values: &mut UiValues,
    loc: &mut Localization,
    f: impl FnOnce(&mut Parts<'_>) -> R,
) -> R {
    let notifications = rn.notifications().clone();
    let me = rn.me().cloned();
    // `FUN_825775C0`: the flow manager's game mode +0x10734 (written by 0x8257B450)
    let event_mode = fe.game_mode == 3;
    let mut drops = FeDrops {
        career: &mut fe.career,
        rules: &mut fe.rules,
        counter: &mut fe.quick_track.counter,
        quick: &fe.quick_track.made,
        class: &fe.ui_drops,
    };
    let mut p = Parts {
        online: rn.online(),
        values,
        profile: &mut fe.profile,
        notifications: &notifications,
        me: me.as_ref(),
        now: crate::game::signin::glue::hub_clock(),
        drops: &mut drops,
        loc,
        event_mode,
        friends: &fe.friends,
        wall: &mut fe.feed,
    };
    f(&mut p)
}

/// The manager's parts of one FE update over the front end, for a driver without the FE update (`dt` s of the clock
/// and the tick): the clock ([`LiveEvents::advance`]), the online manager's update's part with the manager's answers
/// the hub's pump hands over ([`LiveEvents::online_update`]: 0x823CE998 at 0x823D50AC before 0x82383528 at
/// 0x823D5110), then the cache's tick with its listeners ([`cache_tick`]). So the generated drops the frame's answers
/// made (a create's entry, 0x82416A70) have their records and nodes in the frame the answer came. Returns what the
/// tick's rebuild handed over.
pub fn frame(
    live: &mut LiveEvents,
    fe: &mut FrontEnd,
    rn: &mut dyn RiderNet,
    values: &mut UiValues,
    loc: &mut Localization,
    dt: f32,
) -> Option<usize> {
    live.advance(dt);
    with_parts(fe, rn, values, loc, |p| live.online_update(p));
    cache_tick(live, fe, rn, values, loc, dt)
}

/// The cache's tick over the front end (`dt` s): the tick with the expired events' listener and the activity
/// manager's listener of its `DataChanged` ([`LiveEvents::cache_tick`]); when the tick posted it, the globe entity's
/// listener 0x824F16F8 (registered by the entity's constructor 0x824F78D8: the callback at `0x824F791C`, the id
/// 0x7DEE556B at `0x824F795C`), which 0x8263B930 calls inside the same post (r6 = 0 at `0x82418020`): the rebuild
/// 0x824A0C98 on the entity's +0xF4 with its byte +0x54 (`0x824F1704`…`0x824F170C`), the flow manager's getter
/// 0x825775A8 and the unlock pass 0x82578260 (`0x824F1714`; [`crate::game::drop_db::controller_rebuild`]). So the
/// generated drops the FE update's answers made before the tick (in the online manager's update, such as a create's
/// entry, 0x82416A70, which sets +0x9C3EA at 0x82416B3C for the tick's test at 0x82418008) and the tick's own have
/// their records and nodes before anything after the tick runs. The post's listeners read nothing another writes —
/// 0x82459570 the cache's entries, presentations and +0x9C3E9 into the activity manager's list; 0x824F16F8 the cache,
/// the `ui_drop` class, the globe's data and the profile into the drop database, the globe's node map and the
/// profile's drops; the FE meta manager's 0x82383848 does nothing (two stores to its stack, `blr`) — so their order in
/// the post changes nothing, and the tick's part after the post (the public query sent, the event-info sync
/// 0x82417B78) changes nothing they read. Returns what the rebuild handed over (`None`: no post, or no entity yet).
pub fn cache_tick(
    live: &mut LiveEvents,
    fe: &mut FrontEnd,
    rn: &mut dyn RiderNet,
    values: &mut UiValues,
    loc: &mut Localization,
    dt: f32,
) -> Option<usize> {
    let posted = with_parts(fe, rn, values, loc, |p| live.cache_tick(p, dt));
    if posted { crate::game::drop_db::controller_rebuild(fe, &live.cache) } else { None }
}

impl LiveEvents {
    /// 0x82428790(manager+4, eventId, key), slot +4 of the vtable 0x8201E830 that the cache's handler 0x82417058 calls
    /// through its word +0x9C3DC for each `NotifyEventInfoUpdated` ([`Message::InfoUpdated`]; ppcdis
    /// `0x82428790`–`0x824288B8`): with +0x3FC set (`0x824287AC lbz r10,0x3f8(r11)` on manager+4) the drop screen again
    /// for `key` when `event` is the record's (+0x234: `0x824287C0`…`0x824287D8`), else nothing (`0x824287DC`); with
    /// +0x3FC clear the globe's current selection again, whatever the event (`0x824287E4`…`0x824288A8`): a drop's
    /// screen (0x82426C18 with the key its word +8 points to), a range's (0x82428298) or a peak's (0x82428468).
    pub fn listener(
        &mut self,
        s: &mut Screen<'_>,
        event: ssx_ridernet_proto::liveevents::EventId,
        key: u32,
        at: Selection,
    ) {
        if self.in_event_level {
            if self.event() == Some(event) {
                self.show_drop(s, key);
            }
            return;
        }
        match at {
            Selection::Drop(drop) => self.show_drop(s, drop),
            Selection::Range(range) => self.show_range(s, range),
            Selection::Peak(peak) => self.show_peak(s, peak),
            Selection::Other(_) => {}
        }
    }
}

/// `FEJoinCurrentEventMessage` (0x430CBFC1, posted by the equipment screen's 0x825FB660 at `0x825FB6C0` in the FE
/// manager's mode 3) → the FE handler 0x82383B60: in game mode 3 (the flow manager's game mode, 0x825775C0 at
/// `0x82383B78`, `0x82383B7C cmpwi cr6,r3,0x3`) the manager's join 0x8242B580 with FE+0xF4C (`0x82383B88`…`0x82383B94`).
pub fn join_current_event(fe: &mut FrontEnd) {
    fe.note("FEJoinCurrentEventMessage (0x430CBFC1) → 0x82383B60");
    if fe.game_mode == 3 {
        fe.live_calls.push(Call::Join);
    }
}

/// The front end's calls of the last FE update, in order ([`Call`]): the selection with the manager's [`Screen`], the
/// join with its [`Parts`], the level's setup; then the manager's +0x3F0 for the commit's next poll.
pub fn calls(
    live: &mut LiveEvents,
    fe: &mut FrontEnd,
    rn: &mut dyn RiderNet,
    values: &mut UiValues,
    loc: &mut Localization,
) {
    for call in std::mem::take(&mut fe.live_calls) {
        match call {
            Call::Select(selection) => {
                fe.note(format!("live events: slot +0x24 (0x82429400) with {selection:?}"));
                with_screen(fe, rn, values, loc, |s| live.select_node(s, selection));
            }
            Call::Join => {
                fe.note("live events: 0x8242B580, the join");
                // PORT(choice): the Events page's "Watch" of this event (`event_join::watch`): the join is a
                // watcher's, with no entry and no fee. The console had no spectator.
                let watch = fe.event_join.watch.take().is_some_and(|(e, _)| live.event() == Some(e));
                with_parts(fe, rn, values, loc, |p| if watch { live.watch_join(p) } else { live.join(p) });
            }
            Call::Enter => {
                let state = live.enter();
                fe.note(format!("live events: slot +0x38 (0x82425898): the request state +0x3F0 {state}"));
                if state == super::enter::request::READY {
                    live.build_roster(&fe.career);
                    fe.note(format!("live events: the roster 0x82425150: {:?}", live.roster_rows));
                }
            }
            Call::Create(definition) => {
                fe.note("live events: 0x5DCDE280 → 0x8242B098, the create");
                // the own events' limit as the session's config says it (`max_own_running`; 3 without it)
                let own_running = ssx_ridernet_proto::util::ClientConfig::own_running(rn.client_config());
                with_parts(fe, rn, values, loc, |p| live.create(p, &definition, own_running));
            }
            Call::MetaUpdate => {
                // (0x8242C018's 0x824ACB28 for UI 0x229's user: the port's sign-in state)
                let xam = crate::game::signin::status::xam_state(rn.link());
                if with_parts(fe, rn, values, loc, |p| live.meta_update(p, xam)) {
                    super::disconnect::notice_posted(fe);
                }
            }
            Call::Post(n, event_mode) => {
                fe.note(format!("live events: message {:#010x} → its handler (game mode 3: {event_mode})", n.id()));
                live.fe_notification(n, event_mode);
            }
            Call::Repost(drop) => {
                fe.note(format!("live events: 0x824291F0 again with {drop:#010x} (the results' repost)"));
                with_parts(fe, rn, values, loc, |p| live.repost(p, drop));
            }
            Call::Listener { event, drop } => {
                fe.note(format!("live events: 0x82428790 {{{}, {drop:#010x}}} behind a post", u32::from(event)));
                listen(live, fe, rn, values, loc, event, drop);
            }
            Call::CreateFee => {
                let fee = live.record.as_ref().map_or(0, |r| r.entry_fee);
                fe.note(format!("live events: 0x8242A300's fee behind the node's post (the record's EFEE {fee})"));
                with_parts(fe, rn, values, loc, |p| live.create_fee(p));
            }
            Call::Queued(n) => {
                let event_mode = fe.game_mode == 3;
                fe.note(format!(
                    "live events: queued message {:#010x} → map +0x430 (game mode 3: {event_mode})",
                    n.id()
                ));
                live.fe_notification(n, event_mode);
            }
            Call::ModeSlot { leaving } if live.executable.runs_head_to_head() => {
                fe.note(format!("live events: slot {} (3.02's heat quit)", if leaving { "+0x14" } else { "+0x10" }));
                with_parts(fe, rn, values, loc, |p| live.heat_mode_slot(p, leaving));
            }
            Call::ReadyUpToggle if live.executable.runs_head_to_head() => {
                fe.note("live events: message 0x7BB4A1D7 → TU2 0x823F5EA0, the heat's ready-up toggle");
                with_parts(fe, rn, values, loc, |p| live.heat_ready_toggle(p));
            }
            // (the disc's and 1.02's: slots +0x10 / +0x14 are the empty 0x82437340, and no provider posts the toggle)
            Call::ModeSlot { .. } | Call::ReadyUpToggle => {}
        }
    }
    // (+0x3F0 for the commit's next poll, [`FrontEnd::live_request`])
    fe.live_request = live.request_state();
}

/// What the manager posted for the front end this frame, taken from its messages before they are logged: each event
/// info for the listener 0x82428790 (only while the cache's +0x9C3DC is set,
/// [`super::cache::EventCache::info_updated`]), and the posts whose listeners need the front end's environment, in
/// their order ([`Post`]: a filled entry, an entry that changed, the created event's node, the create's result, the
/// join's result), for [`crate::game::GameUi::live_posts`] in the same pass. The console's handler 0x82417058 calls
/// the listener and then posts 0xA053F399, whose listeners run inside the post (0x8263B930 with r6 = 0), before the
/// next notification's call: a listener with no post before it in this frame runs here, one behind a post waits in
/// its place ([`Post::Info`]).
pub fn answers(
    live: &mut LiveEvents,
    fe: &mut FrontEnd,
    rn: &mut dyn RiderNet,
    values: &mut UiValues,
    loc: &mut Localization,
) {
    // (the messages of this frame: a listener's own messages, appended behind them, are not answers of it; the posts
    // of this frame: the game takes them in the same pass, `GameUi::live_posts`)
    let count = live.messages.len();
    let posted = fe.live_posts.len();
    for i in 0..count {
        let Some(m) = live.messages.get(i) else { break };
        match *m {
            Message::JoinResult(code) => fe.live_posts.push(Post::JoinResult(code)),
            Message::CreateResult(code) => fe.live_posts.push(Post::CreateResult(code)),
            Message::EntryFilled { track, .. } | Message::PublicRows { track } => {
                fe.live_posts.push(Post::EntryFilled(track))
            }
            Message::EntryChanged { drop, .. } => fe.live_posts.push(Post::EntryChanged(drop)),
            Message::SelectedGlobeNode { event } => {
                // the second word: the created entry's drop (0x82416A70's `out`, entry+0x200 through 0x82EABE88;
                // `0x8242A568`…`0x8242A594`): the newest entry of the event (0x82416A70 appends one even beside a
                // cached entry of the same `EID`), 0 when the cache took no entry for it (`insert_created`)
                let drop = live.cache.entries.iter().rev().find(|e| e.event == event).map_or(0, |e| e.drop.key());
                fe.live_posts.push(Post::Node(drop));
            }
            Message::CreateFee => fe.live_posts.push(Post::CreateFee),
            Message::InfoUpdated { event, drop } if fe.live_posts.len() == posted => {
                listen(live, fe, rn, values, loc, event, drop);
            }
            Message::InfoUpdated { event, drop } => fe.live_posts.push(Post::Info { event, drop }),
            _ => {}
        }
    }
    if live.removed_notice() {
        fe.live_posts.push(Post::EventRemoved);
    }
}

/// The manager's listener 0x82428790 for an event info, with the globe's selection as it is at the call.
fn listen(
    live: &mut LiveEvents,
    fe: &mut FrontEnd,
    rn: &mut dyn RiderNet,
    values: &mut UiValues,
    loc: &mut Localization,
    event: ssx_ridernet_proto::liveevents::EventId,
    drop: u32,
) {
    let at = fe.globe_selection;
    with_screen(fe, rn, values, loc, |s| live.listener(s, event, drop, at));
}

/// One post's front-end listener ([`Post`]): the router's screen action raised (delivered at once by the caller,
/// `GameUi::fe_call`), or the node handler ([`crate::game::fe::globe::custom_list::node_message`]), whose call of the
/// manager the caller hands over right after it ([`calls`]); a listener call kept behind a post handed over the same
/// way ([`Call::Listener`]).
pub fn deliver(fe: &mut FrontEnd, env: &mut FeEnv, post: Post) {
    match post {
        Post::EntryFilled(track) => {
            fe.note(format!(
                "live events: 0x481D9669 {{{:#010x}}} → 0x82407CE8: A_TrackGlobalEventInfoChanged",
                track.0
            ));
            // 0x82407CE8: the value 0x82F92F70 makes of the message's first word (`0x82407D14 lwz r4,0x0(r31)`)
            let param = crate::game::fe::ActionParam::number(f64::from(track.0));
            fe.game_actions.push(("A_TrackGlobalEventInfoChanged".into(), param));
        }
        Post::EntryChanged(drop) => {
            fe.note(format!("live events: 0xA053F399 {{{drop:#010x}}} → 0x82407D50: A_TrackGlobalEventInfoChanged"));
            // 0x82407D50: the value 0x82F92F70 makes of the payload's first word (`0x82407D7C lwz r4,0x0(r31)`)
            let param = crate::game::fe::ActionParam::number(f64::from(drop));
            fe.game_actions.push(("A_TrackGlobalEventInfoChanged".into(), param));
        }
        Post::Info { event, drop } => fe.live_calls.push(Call::Listener { event, drop }),
        Post::CreateFee => fe.live_calls.push(Call::CreateFee),
        Post::Node(drop) => {
            fe.note(format!("live events: 0xDB93F5D1 {{3, {drop:#010x}}} (0x8242A300) → 0x8238B320"));
            crate::game::fe::globe::custom_list::node_message(fe, env, Selection::Drop(drop));
        }
        Post::CreateResult(code) => create_result(fe, env.values, env.loc, code),
        Post::JoinResult(code) => join_result(fe, code),
        Post::EventRemoved => event_removed(fe, env),
    }
}

/// The ride's event was removed by the service ([`Post::EventRemoved`]): UI 0x99 `FE_PopupBody` the port's
/// `TXT_AVA_EVENT_REMOVED`, the ride paused for it (the pause manager's reason 2, as the console's online notice asks
/// it, [`super::disconnect::notice_posted`]) and the port's message raised ([`REMOVED_MESSAGE`]: over every popup,
/// its OK invokes [`QUIT_FOR_DISCONNECTION`]); without the port's message the quit is invoked at once.
// Docs/architecture/ridernet-events.md §2.7
// PORT(choice): a ride in a withdrawn event ends cleanly with a plain message of the port's own, then the gameplay's
// quit for a disconnection without its main-menu return (`QuitStaging`'s `doQuit`: the run not posted, back on the
// drop screen); the console had no withdrawal (its disconnect popup's title, TXT_NETWORK_DISCONNECT_POPUP_TITLE, would
// name a network fault that did not happen).
fn event_removed(fe: &mut FrontEnd, env: &mut FeEnv) {
    env.values.set_str(crate::game::fe::popup::POPUP_BODY, env.loc.text("TXT_AVA_EVENT_REMOVED"));
    if fe.simulation {
        fe.game_pause.set(crate::game::fe::pause::reason::R2, true);
    }
    if fe.popups.defs.iter().any(|d| d.name == REMOVED_MESSAGE) {
        fe.note("live events: the ride's event was removed: its message (ava_event_removed)");
        env.nav_events.push(REMOVED_MESSAGE.into());
    } else {
        fe.note("live events: the ride's event was removed: the gameplay's quit for a disconnection");
        env.nav_events.push(QUIT_FOR_DISCONNECTION.into());
    }
}

/// The FE router's 0x82407B50 for 0xBA9B5B6D {code}: the value 0x82F92F70 makes of the payload's first word (type 2,
/// the word at +0xC; `0x82407B7C lwz r4,0x0(r31)`), then the screen action `A_LiveEventJoinResult` with it through
/// 0x82407468 (`0x82407B9C`), delivered by the caller at once: 0xAC100001 (r6 = 0, `0x82407528`) → 0x82F9D480, which
/// tries the registrants newest first and calls the first that has the name — the equipment screen's 0x825FDC78
/// (`0x825FEC40 lwz r4,0xc(r30)` → 0x825FB1D0) — and does nothing when none has it (`0x82F9D514`).
fn join_result(fe: &mut FrontEnd, code: i32) {
    fe.note(format!("live events: 0xBA9B5B6D {{{code}}} → 0x82407B50: A_LiveEventJoinResult"));
    let param = crate::game::fe::ActionParam::number(f64::from(code));
    fe.game_actions.push(("A_LiveEventJoinResult".into(), param));
}

/// The text the FE router's 0x824079F0 shows for a create's result `code` (the switch at `0x82407A48`…`0x82407AC0`,
/// unsigned: `cmplwi cr6,r11,0x3`).
pub fn create_result_text(code: i32) -> &'static str {
    match code {
        0 => "TXT_GLOBAL_EVENT_CREATE_SUCCESS",
        1 => "TXT_GLOBAL_EVENT_CREATE_FAILURE_MAX_EVENTS_ON_SERVER",
        2 => "TXT_GLOBAL_EVENT_CREATE_FAILURE_MAX_EVENTS_CREATED",
        3 => "TXT_GLOBAL_EVENT_CREATE_FAILURE_MAX_EVENTS_CREATED_ON_DROP",
        // PORT(choice): the port's own code for its own refusal (`LiveEvents::create_answer`), with the port's text in
        // the same popup; the console's codes end at 4.
        5 => "TXT_AVA_PUBLIC_EVENTS_OFF",
        _ => "TXT_GLOBAL_EVENT_CREATE_FAILURE_GENERIC",
    }
}

/// The FE router's 0x824079F0 for 0x5D5875E2 {code}: UI 0x99 `FE_PopupBody` = [`create_result_text`] localised
/// (0x8256A878, then 0x823A1958 at `0x82407AEC`), then the screen action `A_LiveEventCreateResult` with a flag, set
/// for code 0 alone (0x82F93058 with r29, `0x82407B00`…`0x82407B20`, through 0x82407468; the `customevent`
/// provider's 0x82606F28).
fn create_result(fe: &mut FrontEnd, values: &mut UiValues, loc: &mut Localization, code: i32) {
    let text = loc.text(create_result_text(code));
    values.set_str(crate::game::fe::popup::POPUP_BODY, text);
    fe.note(format!("live events: 0x5D5875E2 {{{code}}} → 0x824079F0: UI 0x99, A_LiveEventCreateResult"));
    let param = crate::game::fe::ActionParam::number(if code == 0 { 1.0 } else { 0.0 });
    fe.game_actions.push(("A_LiveEventCreateResult".into(), param));
}

/// The game as the host of its online parts (each in its place in `GameUi::fe_update`, its posts after each part's
/// answers; a driver's [`crate::game::signin::glue::game_frame`]).
impl crate::game::signin::glue::FrameHost for crate::game::GameUi {
    fn parts(&mut self) -> Option<crate::game::signin::glue::FrameParts<'_>> {
        let fe = self.fe.as_mut()?;
        Some(crate::game::signin::glue::FrameParts {
            live: &mut self.live_events,
            fe,
            ridernet: self.ridernet.get(),
            values: &mut self.values,
            loc: &mut self.loc,
        })
    }

    fn posts(&mut self) {
        // (3.02's heat results award their rider XP inside the update's handler, before its save)
        self.live_heat_xp();
        self.live_posts();
    }
}

impl crate::game::GameUi {
    /// The manager's posts of an online part ([`FrontEnd::live_posts`]) right after [`answers`], before the part's
    /// messages are logged: each to its listener ([`deliver`]) with the front end's environment, the screen action it
    /// raised to its provider at once ([`crate::game::GameUi::fe_call`]: 0x82F9D480 inside the router's post), then
    /// the manager's calls the listener made, as the node handler calls slot +0x24 inside itself ([`calls`]). So the
    /// created node's handler sets the globe's focus, `GLOBE_DropId` among it, before the create's result reaches
    /// 0x82606F28, which reads it; and the join's result reaches the equipment screen's 0x825FB1D0 (the save, or the
    /// refusal's popup) in the part of its answer, before the part's messages are taken
    /// ([`crate::game::signin::glue::take_messages`]) and before the FE update's next part.
    pub fn live_posts(&mut self) {
        let Some(fe) = self.fe.as_mut() else { return };
        for post in std::mem::take(&mut fe.live_posts) {
            self.fe_call(|fe, env| deliver(fe, env, post));
            if let Some(fe) = self.fe.as_mut()
                && !fe.live_calls.is_empty()
            {
                calls(&mut self.live_events, fe, self.ridernet.get(), &mut self.values, &mut self.loc);
            }
        }
    }

    /// The FE meta manager's `MsgTriggerRaceStart` handler 0x82399DA8 on its first race start of the level (FE+0xF53
    /// clear, `0x82399E14`): the current mode's slot +0x0C with FE+0xFB8 (`0x82399E90`…`0x82399EBC`), in game mode 3
    /// the live event manager's 0x8241D4B0. (The other modes' slot +0x0C is the HUD feed's, `feed`.)
    pub fn live_race_start(&mut self) {
        let Some(fe) = self.fe.as_mut().filter(|f| f.game_mode == 3) else { return };
        fe.note("MsgTriggerRaceStart (0x82399DA8): slot +0x0C (0x8241D4B0)");
        let live = &mut self.live_events;
        with_parts(fe, self.ridernet.get(), &mut self.values, &mut self.loc, |p| live.race_start(p));
    }

    /// The level start's manager slots (`FSGameSimulationBE_Step` 0x823D2DF0 calls 0x8239A550 at `0x823D2F1C` in each
    /// frame of its level-start branch) in game mode 3: while FE+0x1FCD is clear (`0x8239A5A0`) the online ride's start,
    /// slot +0x2C 0x8242F050 (`0x8239A5F8`…`0x8239A600`), and FE+0x1FCD set (`0x8239A60C`); then slot +0x30
    /// 0x82420D18 (`0x8239A640`…`0x8239A648`), whose answer ends the level start (`0x8239A64C`…`0x8239A6C0`: message
    /// 0xF19EE57A through 0x823AE0D0). Returns whether the level start may end: in another game mode true (its slots
    /// +0x2C / +0x30 are the port's level side's), in game mode 3 slot +0x30's answer, which makes the racers' entities
    /// in `spawner` (the level's) while it is yes ([`LiveEvents::level_start_poll`]). [`Self::live_level_started`] then
    /// clears FE+0x1FCD (`0x8239A6CC`).
    pub fn live_level_start(&mut self, spawner: Option<&mut ssx_physics::session::bots::spawner::Spawner>) -> bool {
        let Some(fe) = self.fe.as_mut().filter(|f| f.game_mode == 3) else { return true };
        if !fe.drop_start_done {
            fe.drop_start_done = true;
            fe.note("level start (0x8239A550): slot +0x2C (0x8242F050), the online ride's start");
            let live = &mut self.live_events;
            with_parts(fe, self.ridernet.get(), &mut self.values, &mut self.loc, |p| live.start_ride(p));
        }
        self.live_events.level_start_poll(spawner)
    }

    /// The results message's handlers in game mode 3 (`0x823833A8` gives the live event manager as the current mode):
    /// the results 0xD157D318 → 0x82399C80 call its vt+0x18 0x8242EB80 ([`LiveEvents::finished`], `0x82399CF8`), the
    /// failed results 0x8E48348C → 0x82396070 its vt+0x20 0x8242EE98 ([`LiveEvents::ended`], `0x823960E8`), each with
    /// FE+0xFB8 and the payload. Neither makes a results object (`FUN_8247D860`). The XP each returns goes to
    /// `Results_AddRiderXp` 0x8238DC18, which 0x8242DE60 calls inside the hook
    /// ([`crate::game::hud::results::add_rider_xp`]); the manager's `FEShowResultsScreenMessage {1}` (0x823C7310 from
    /// 0x8242AFB0, a post with no deferral, so its listener runs inside it) → 0x82407560: `Results` {0x22} to the `hud`
    /// provider (`go_to_liveevent_results`, [`crate::game::fe::hud_provider::results_message`]). The handlers' own
    /// writes after the call (the camera's type, `RESULT_DeathBody`) are the caller's.
    pub fn live_results(&mut self, ride: super::ride_end::RideEnd, r: &ssx_physics::event::EventResult) {
        let bounds = super::ride_end::XpBounds::of(self.ridernet.get().client_config());
        let drop_type = u32::try_from(self.event_type).unwrap_or(u32::MAX);
        let Some(fe) = self.fe.as_mut().filter(|f| f.game_mode == 3) else { return };
        let from = self.live_events.messages.len();
        let live = &mut self.live_events;
        let failed = r.failed;
        fe.note(if failed {
            "the failed results (0x8E48348C → 0x82396070): vt+0x20 (0x8242EE98)"
        } else {
            "the results (0xD157D318 → 0x82399C80): vt+0x18 (0x8242EB80)"
        });
        let xp = with_parts(fe, self.ridernet.get(), &mut self.values, &mut self.loc, |p| {
            if failed { live.ended(p, r, ride, bounds) } else { live.finished(p, r, drop_type, ride, bounds) }
        });
        // the screen's post comes from 0x8242AFB0, before the XP (0x8242DE60 after it in both hooks)
        if self.live_events.messages[from..].contains(&Message::ShowResultsScreen) {
            self.fe_call(|fe, _| crate::game::fe::hud_provider::results_message(fe, 1));
        }
        if let Some(xp) = xp {
            self.award_rider_xp(xp);
        }
    }

    /// `FSGameSimulationBE`'s begin (0x823D3258) posts 0x679CD6E4, whose FE meta manager handler calls the current game
    /// mode's slot +0x08: in game mode 3 the manager's — the disc's 0x824250D0 posts the event's message 0x41B241D4
    /// only (the level's audio takes it), 3.02's TU2 0x82400398 also sets the heat up ([`LiveEvents::heat_setup`]).
    pub fn live_simulation_begin(&mut self) {
        let Some(fe) = self.fe.as_mut().filter(|f| f.game_mode == 3) else { return };
        if !self.live_events.head_to_head() {
            return;
        }
        fe.note("0x679CD6E4: slot +0x08 (TU2 0x82400398), the heat's set-up");
        let live = &mut self.live_events;
        with_parts(fe, self.ridernet.get(), &mut self.values, &mut self.loc, |p| live.heat_setup(p));
    }

    /// 3.02's `IsHeadToHeadEvent` (TU2 0x82541EC8): the flow's game mode (+0x10734) 3 and UI 0x1A9
    /// (`LIVEEVENT_IsHeadToHeadEvent`, [`super::ui::IS_HEAD_TO_HEAD_EVENT`]); false without the update, whose code has
    /// no such test.
    pub fn head_to_head_event(&self) -> bool {
        self.live_events.executable.runs_head_to_head()
            && self.fe.as_ref().is_some_and(|f| f.game_mode == 3)
            && self.values.bool(super::ui::IS_HEAD_TO_HEAD_EVENT)
    }

    /// The rider XP the heat's results award (`TU2 0x82398928` from TU2 0x823F9300 at TU2 0x823F9514, 3.02's
    /// `Results_AddRiderXp`), each as [`Self::live_results`] awards a run's.
    pub fn live_heat_xp(&mut self) {
        for xp in std::mem::take(&mut self.live_events.heat.xp_awards) {
            self.award_rider_xp(xp);
        }
    }

    /// `Results_AddRiderXp` 0x8238DC18 with `xp` ([`crate::game::hud::results::add_rider_xp`]), then the branch after
    /// 0x8238DDFC: a level-up's geotag grant (the profile out of the front end while it runs).
    fn award_rider_xp(&mut self, xp: i32) {
        let Some(fe) = self.fe.as_mut() else { return };
        let levels = crate::game::hud::results::add_rider_xp(fe, &mut self.values, &mut self.loc, xp);
        let mut profile = std::mem::take(&mut fe.profile);
        let grant = crate::game::geocache::grant::Grant {
            fe: &mut *fe,
            profile: &mut profile,
            geocache: &mut self.geocache,
            ridernet: self.ridernet.get(),
            values: &mut self.values,
            loc: &mut self.loc,
        };
        grant.level_up(levels);
        fe.profile = profile;
    }

    /// The level start's end (0x8239A550's `0x8239A6C8`…`0x8239A6CC`): FE+0x1FCD cleared, so the next level start calls
    /// slot +0x2C again.
    pub fn live_level_started(&mut self) {
        if let Some(fe) = self.fe.as_mut()
            && std::mem::take(&mut fe.drop_start_done)
        {
            fe.note("level start (0x8239A550): slot +0x30 (0x82420D18) answered: the level start ends");
        }
    }
}

/// The ride's side of the manager's messages ([`Message::reaches_ride`]): the level takes them each frame and answers
/// the two ends the console's ghost controller called back (round rngeride1).
impl crate::game::GameUi {
    /// The manager's messages for the ride since the level last took them ([`FrontEnd::live_ride`]), in their order.
    pub fn take_live_ride(&mut self) -> Vec<Message> {
        self.fe.as_mut().map(|fe| std::mem::take(&mut fe.live_ride)).unwrap_or_default()
    }

    /// The leader ghost's load ended (`GhostCache_Update` 0x8253FB78's state 4 calls its delegate with the success
    /// count, whatever it is): the delegate 0x8241C6E0, the timing ping ([`LiveEvents::ping`]).
    pub fn live_leader_ghost_loaded(&mut self) {
        let Some(fe) = self.fe.as_mut() else { return };
        let live = &mut self.live_events;
        with_parts(fe, self.ridernet.get(), &mut self.values, &mut self.loc, |p| live.ping(p));
    }

    /// The ghost task waits for the run's deflated recording ([`LiveEvents::awaits_ghost_recording`]).
    pub fn live_awaits_ghost_recording(&self) -> bool {
        self.live_events.awaits_ghost_recording()
    }

    /// The ghost task's deflate ended (0x82540F50) with the run's deflated ghost file ([`LiveEvents::ghost_recording`]).
    pub fn live_ghost_recording(&mut self, file: Option<Vec<u8>>) {
        let Some(fe) = self.fe.as_mut() else { return };
        let live = &mut self.live_events;
        with_parts(fe, self.ridernet.get(), &mut self.values, &mut self.loc, |p| live.ghost_recording(p, file));
    }
}
