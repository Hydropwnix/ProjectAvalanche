//! Global Events in the game: the live event manager (`FMMetaManager` +0xF4C, 0x458 bytes, ctor 0x8242F708; game mode
//! 3) and the online data cache's live events (`Docs/architecture/ridernet-gameevents.md`): the events known
//! ([`cache`]), joining one, a ride's start with its fee and the leader it is shown, the ride's result posted and its
//! answer, the end of an event and its last call, the countdown ([`clock`]), the brackets ([`brackets`]) and a
//! custom event created ([`create`]). It sends through the game's `Online` ([`crate::game::ridernet`]) and polls its
//! requests once a frame. The front end reaches it through [`front`]: the globe's selection in game mode 3, the join
//! from the equipment screen, the level's setup and commit, the race start and the level start.

pub mod bigworld;
pub mod board;
pub mod brackets;
pub mod cache;
pub mod clock;
pub mod competing;
pub mod create;
pub mod disconnect;
pub mod drops;
pub mod enter;
pub mod fee;
pub mod front;
pub mod ghost_task;
pub mod heat;
pub mod packages;
pub mod results_screen;
pub mod ride_end;
pub mod roster;
pub mod run;
pub mod screen;
pub mod switch;
pub mod top_friends;
pub mod watch;

#[cfg(test)]
pub(crate) mod tests;

use ssx_assets::career::Profile;
use ssx_ridernet_proto::DropKey;
use ssx_ridernet_proto::liveevents::{BracketInfo, EventId};
use ssx_ridernet_proto::online::Online;
use ssx_ridernet_proto::session::SessionUser;

use crate::game::loc::{FormatArg, Localization, format_positional};
use crate::game::notifications::Notifications;
use crate::game::values::UiValues;

/// The lanes of the manager's and the cache's notifications (LiveEvents' receive handler 0x82AEE680 → the user
/// session's records 1…4: 0x82AEE418 / 0x82AEE460 / 0x82AEE4A8 / 0x82AEE4F0 install, 0x82AEE438 / 0x82AEE480 /
/// 0x82AEE4C8 / 0x82AEE510 clear).
pub mod lane {
    use crate::game::notifications::Lane;
    use ssx_ridernet_proto::Component;

    /// 200 `NotifyBracketInfoUpdated` → record 1, the cache's 0x82417160.
    pub const BRACKETS: Lane = Lane { component: Component::LiveEvents, id: 200 };
    /// 201 `NotifyEventInfoUpdated` → record 2, the cache's 0x82417058.
    pub const INFO: Lane = Lane { component: Component::LiveEvents, id: 201 };
    /// 202 `NotifyEventLastCall` → record 3, the manager's 0x82423550.
    pub const LAST_CALL: Lane = Lane { component: Component::LiveEvents, id: 202 };
    /// 203 `NotifyEventOver` → record 4, the manager's 0x8241E188.
    pub const OVER: Lane = Lane { component: Component::LiveEvents, id: 203 };
    /// The port's `Notification::LiveEventRemoved` (its id 0xF000, `LIVE_EVENT_REMOVED`) → the cache's
    /// `EventCache::remove_event`.
    // Docs/architecture/ridernet-events.md §2.7
    // PORT(choice): a lane of the port's own beside the console's four, for the service's notice that a custom event
    // was withdrawn; the console's LiveEvents switch 0x82AEE680 has the cases 200…203 (3.02's TU2 0x82ABF7D0 adds 204)
    // and none removes an entry.
    pub const REMOVED: Lane =
        Lane { component: Component::LiveEvents, id: ssx_ridernet_proto::notifications::LIVE_EVENT_REMOVED };
}

/// The UI values the manager writes, by name (`value_names::ui_key`: the slot keys, one for every image).
pub mod ui {
    use crate::game::value_names::ui_key;

    pub const DROP_COST: u16 = ui_key("DROP_DropCost");
    pub const DROP_COST_LOCALIZED: u16 = ui_key("DROP_DropCostLocalized");
    pub const DROP_IS_MEMBER: u16 = ui_key("DROP_IsMember");
    pub const HUD_EVENT_TIMER_ACTIVE: u16 = ui_key("HUD_EventTimerActive");
    pub const DROP_DATA_ENABLED: u16 = ui_key("LIVEEVENT_DropDataIsEnabled");
    pub const CUSTOM_EVENT_KEYS: u16 = ui_key("LIVEEVENT_DROPSCREEN_CustomEventKeys");
    pub const CUSTOM_EVENT_NAMES: u16 = ui_key("LIVEEVENT_DROPSCREEN_CustomEventNames");
    pub const IS_CUSTOM_EVENT: u16 = ui_key("LIVEEVENT_DROPSCREEN_IsCustomEvent");
    pub const IS_CUSTOM_SEED: u16 = ui_key("LIVEEVENT_DROPSCREEN_IsCustomSeed");
    pub const SETTING_WINNER_TAKE_ALL: u16 = ui_key("LIVEEVENT_DROPSCREEN_SettingWinnerTakeAll");
    pub const SETTING_SHOW_GHOST: u16 = ui_key("LIVEEVENT_DROPSCREEN_SettingShowGhost");
    pub const SETTING_NETWORK_SIZE: u16 = ui_key("LIVEEVENT_DROPSCREEN_SettingNetworkSize");
    pub const SETTING_REWIND_ENABLED: u16 = ui_key("LIVEEVENT_DROPSCREEN_SettingRewindEnabled");
    pub const GOAL_HEADING_ICON: u16 = ui_key("LIVEEVENT_DROPSCREEN_GoalHeadingIcon");
    pub const DURATION_TIME_TEXT: u16 = ui_key("LIVEEVENT_DROPSCREEN_durationTimeDisplayText");
    pub const LIFETIME_EARNINGS: u16 = ui_key("LIVEEVENT_LifetimeEarnings");
    pub const MODE_DATA_ENABLED: u16 = ui_key("LIVEEVENT_ModeDataIsEnabled");
    pub const NUM_FRIENDS_COMPETING: u16 = ui_key("LIVEEVENT_NumFriendsCompeting");
    pub const NUM_LIVE_EVENTS: u16 = ui_key("LIVEEVENT_NumLiveEvents");
    pub const NUM_USER_ACTIVE_EVENTS: u16 = ui_key("LIVEEVENT_NumUserActiveEvents");
    pub const RANGE_DATA_ENABLED: u16 = ui_key("LIVEEVENT_RangeDataIsEnabled");
    pub const USER_BEST_STRING: u16 = ui_key("LIVEEVENT_UserBestString");
    pub const BEST_RESULT_LABEL: u16 = ui_key("LIVEEVENT_UserBracketBestResultLabel");
    pub const USER_BRACKET_ICON: u16 = ui_key("LIVEEVENT_UserBracketIcon");
    pub const USER_BRACKET_STRING: u16 = ui_key("LIVEEVENT_UserBracketString");
    pub const USER_POT_SHARE_LOCALIZED: u16 = ui_key("LIVEEVENT_UserPotShareLocalized");
    pub const DROP_NAME: u16 = ui_key("LIVEEVENT_dropname");
    pub const EVENT_NAME: u16 = ui_key("LIVEEVENT_eventname");
    pub const PEAK_NAME: u16 = ui_key("LIVEEVENT_peakname");
    pub const DURATION: u16 = ui_key("LIVEEVENT_duration");
    pub const RESET_COST: u16 = ui_key("LIVEEVENT_resetcost");
    pub const BRACKET_PLAYER_SCORE: u16 = ui_key("LIVEEVENT_BracketPlayerScore");
    pub const IN_GAME_LEADERBOARD_BRACKETS: u16 = ui_key("LIVEEVENT_InGameLeaderboardBrackets");
    pub const SHOW_LEADER_GHOST: u16 = ui_key("LIVEEVENT_ShowLeaderGhost");
    pub const SHOW_LEADERBOARD: u16 = ui_key("LIVEEVENT_ShowLeaderboard");
    /// 0x1A3 … 0x1A9 `LIVEEVENT_Disallow{WingSuit, IceAxe, Armour, Thermal, Oxygen, HeadLamp, PulseGoggles}`.
    pub const DISALLOW_WINGSUIT: u16 = ui_key("LIVEEVENT_DisallowWingSuit");
    pub const DISALLOW_REWIND: u16 = ui_key("LIVEEVENT_DisallowRewind");
    pub const GEAR_LEVEL_RESTRICTION: u16 = ui_key("LIVEEVENT_GearLevelRestriction");
    pub const ENDED_MESSAGE: u16 = ui_key("LIVEEVENT_Ended_Message");
    pub const BANK: u16 = ui_key("USER_bank");
    pub const HUD_GHOST1_NAME: u16 = ui_key("HUD_Ghost1Name");
    pub const HUD_GHOST1_RANK: u16 = ui_key("HUD_Ghost1Rank");
    pub const HUD_GHOST1_TIME: u16 = ui_key("HUD_Ghost1Time");
    pub const HUD_GHOST2_NAME: u16 = ui_key("HUD_Ghost2Name");
    pub const HUD_GHOST2_RANK: u16 = ui_key("HUD_Ghost2Rank");
    pub const HUD_GHOST2_TIME: u16 = ui_key("HUD_Ghost2Time");
    pub const HUD_LEADER_NAME: u16 = ui_key("HUD_LeaderName");
    pub const HUD_LEADER_TIME: u16 = ui_key("HUD_LeaderTime");
    pub const HUD_LEADERBOARD_IS_ACTIVE: u16 = ui_key("HUD_LeaderboardIsActive");
    pub const HUD_PLAYER_RANK: u16 = ui_key("HUD_PlayerRank");
    pub const HUD_RACE_STARTED: u16 = ui_key("HUD_RaceStarted");
    pub const HUD_RANK_IS_ACTIVE: u16 = ui_key("HUD_RankIsActive");
    pub const REMAINING_TIME_TEXT: u16 = ui_key("LIVEEVENT_DROPSCREEN_remainingTimeDisplayText");
    pub const REMAINING_TIME_STATE: u16 = ui_key("LIVEEVENT_DROPSCREEN_remainingTimeState");
    pub const IS_EVENT_TIME_ZERO: u16 = ui_key("LIVEEVENT_IsEventTimeZero");
    pub const IS_EVENT_FINISHED: u16 = ui_key("LIVEEVENT_IsEventFinished");
    pub const LEADER_GAMERTAG: u16 = ui_key("LIVEEVENT_LeaderGamertag");
    pub const LEADER_SCORE: u16 = ui_key("LIVEEVENT_LeaderScore");
    pub const LEADERBOARD_ENABLED: u16 = ui_key("LIVEEVENT_LeaderboardEnabled");
    pub const LEADERBOARD_COMPACT: u16 = ui_key("LIVEEVENT_LeaderboardUseCompactState");
    pub const NEXT_BRACKET_EARNINGS: u16 = ui_key("LIVEEVENT_NextBracketEarnings");
    pub const NEXT_BRACKET_SCORE: u16 = ui_key("LIVEEVENT_NextBracketScore");
    pub const NEXT_BRACKET: u16 = ui_key("LIVEEVENT_NextBracket");
    pub const NUM_USERS: u16 = ui_key("LIVEEVENT_NumUsers");
    pub const POT_SIZE: u16 = ui_key("LIVEEVENT_PotSize");
    pub const USER_BEST: u16 = ui_key("LIVEEVENT_UserBest");
    pub const USER_BRACKET: u16 = ui_key("LIVEEVENT_UserBracket");
    pub const USER_POT_SHARE: u16 = ui_key("LIVEEVENT_UserPotShare");
    pub const CURRENT_SCORE: u16 = ui_key("LIVEEVENT_currentscore");
    pub const ENDED_WHILE_PAUSED: u16 = ui_key("LIVEEVENT_EndedWhilePaused");
    pub const POST_RESULT: u16 = ui_key("LIVEEVENT_postresult");
    pub const PREV_BEST: u16 = ui_key("LIVEEVENT_prevbest");
    pub const PREV_RANK: u16 = ui_key("LIVEEVENT_prevrank");
    pub const REMAINING_MS: u16 = ui_key("LIVEEVENT_remainingms");
    pub const SCORE_ID: u16 = ui_key("LIVEEVENT_scoreid");
    pub const PROJECTED_BRACKET: u16 = ui_key("LIVEEVENT_ProjectedCurrentRunBracketIndex");
    pub const POST_COMPLETED: u16 = ui_key("MODE_ispostcompleted");
    pub const POST_SUCCESSFUL: u16 = ui_key("MODE_ispostsuccessful");
    // title update 3.02's own (TU2 0x82537670 registers them; the disc's table has none of them)
    /// 3.02 0x1A8: the configuration's `h2h_enabled` (the sign-in operation's destructor TU2 0x82478F88).
    pub const IS_HEAD_TO_HEAD_ENABLED: u16 = ui_key("LIVEEVENT_IsHeadToHeadEnabled");
    /// 3.02 0x1A9: the event on the drop is a head-to-head one (TU2 0x823FC138; cleared TU2 0x823F5E84, 0x823FC038).
    pub const IS_HEAD_TO_HEAD_EVENT: u16 = ui_key("LIVEEVENT_IsHeadToHeadEvent");
    /// 3.02 0x1AA: the heat's results came (TU2 0x823FE210), cleared by an update of `SST` 0 (TU2 0x823FE264).
    pub const IS_HEAD_TO_HEAD_HEAT_FINISHED: u16 = ui_key("LIVEEVENT_IsHeadToHeadHeatFinished");
    /// 3.02 0x1AB: the heat's pot text (TU2 0x823FD9AC, TU2 0x82400584).
    pub const HEAD_TO_HEAD_SERVER_STATE: u16 = ui_key("LIVEEVENT_HeadToHeadServerState");
    /// 3.02 0x160: the event's countdown speed as text (TU2 0x823FC194).
    pub const SETTING_COUNT_DOWN_SPEED_H2H: u16 = ui_key("LIVEEVENT_DROPSCREEN_SettingCountDownSpeedH2H");
    /// 3.02 0x19B: the create screen makes a head-to-head event (written by the globe's highlight TU2 0x825B96DC).
    pub const CREATE_H2H_EVENT: u16 = ui_key("LIVEEVENT_CreateH2HEvent");
}

/// What the manager and the cache post for other parts of the game (the console's messages through 0x8263B930 and
/// its calls into other managers), in order. Their receivers are not this module's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// 0x10532CE8 {`TRCK`, `EID`, `POOL`, `PCNT`}: an event expired (0x82417E68; handler 0x8241CBF0).
    Expired { track: DropKey, event: EventId, pool: i64, players: u32 },
    /// 0x7DEE556B `DataCacheLiveEventDataChangeMessage`: entries were added or changed.
    DataChanged,
    /// 0x481D9669 {`TRCK`, `EID`}: a record copied into its entry (0x824160E0).
    EntryFilled { track: DropKey, event: EventId },
    /// The port's: the rows of the public custom events on the drop `track` or their sums changed
    /// ([`cache::public`]); the globe's drop screen and list take it as an entry filled on that drop.
    PublicRows { track: DropKey },
    /// 0xA053F399 {key, `EID`}: an entry's bracket, share or pot moved (0x82417160, 0x82417058); `drop` is the
    /// entry's generated drop's key (0x82EABE88 on +0x200, 0 without one).
    EntryChanged { drop: u32, event: EventId },
    /// 0xD25AA556: the brackets of the event the ride follows (0x82417160); the manager's handler 0x82428738 builds
    /// UI 0x17C from them while its record is that event's ([`top_friends`]).
    Brackets { event: EventId, brackets: Vec<BracketInfo> },
    /// The activity manager's 0x824541E8 {event, old bracket, new bracket}: the player's bracket fell (0x82417160).
    BracketFell { event: EventId, from: u32, to: u32 },
    /// The manager's listener 0x82428790 (through the cache's +0x9C3DC, its slot +4 with the `EID` and the generated
    /// drop's key): an event's info came (0x82417058).
    InfoUpdated { event: EventId, drop: u32 },
    /// The activity manager's walk 0x82453708 {event} (3.02 TU2 0x8241AE08): a queried event is gone (0x82416B60,
    /// `INVALID_EVENT_ID`); the front end's `crate::game::fe::notify::event_gone`.
    EventGone { event: EventId },
    /// The port's: the service removed the event (`cache::EventCache::remove_event`); the manager ends a ride in it
    /// ([`LiveEvents::removed_notice`]), the front end takes its notifications out
    /// (`crate::game::fe::notify::event_removed`).
    EventRemoved { event: EventId },
    /// 0xBA9B5B6D, the join's result (0x8243B320; FE router handler 0x82407B50): 0 joined, 1 full, 2 invalid event,
    /// 3 permission denied, 4 another error.
    JoinResult(i32),
    /// 0x5D5875E2, the create's result (0x8243A6F0; FE router handler 0x824079F0): 0 created, 1 the server's limit,
    /// 2 three own events, 3 an own event on the drop, 4 another error; 5 (the port's) public events switched off.
    CreateResult(i32),
    /// 0xDB93F5D1 `SelectedGlobeNodeMessage` {3, the created event's resolved drop}: after a create (0x8242A300).
    SelectedGlobeNode { event: EventId },
    /// Not a post: the create's fee (0x8242A300 at `0x8242A5A0`…`0x8242A5E4`), which the console takes after the node
    /// message's post returned, its listener's selection done; the front end hands it back to the manager in its place
    /// behind that post ([`LiveEvents::create_fee`]).
    CreateFee,
    /// 0x860540D2 `LiveEventLastCall` {`WINC.SCID`} (0x8243A6A0 from 0x82423550; the score manager's 0x824CE420).
    LastCall { score: u32 },
    /// 0x6DC524DD `FEShowResultsScreenMessage` {1} (0x823C7310 from 0x8242AFB0).
    ShowResultsScreen,
    /// The busy icon's loading count of kind 0: one more (0x82586278(0)) or one less (0x825862A8(0)).
    Busy(bool),
    /// 0x82422558: a save request of the save-load manager (0x82457FE8 with the controller, UI 0x229; its completion
    /// 0x8241C5C0 does nothing).
    Save,
    /// The local player's game-state value `index` set (`Entity_GetGameStateValues` 0x8236DD70, component 0x179B1051):
    /// 0x8242D6D0 clears 0x2C `BLN_RewindEnabled` for an event without rewinds (the bool setter vt+0x34, 0x8242DC64);
    /// 0x824AC960 writes the ride's record code as 0x55 `INT_TrackEndReaction` (0x824AC8C0, the int setter vt+0x44 at
    /// `0x824AC93C`), which the standard outro's NIS reads (0x824E8158). The ride's (`ssx_physics::session::Session::
    /// write_player_value`).
    PlayerStateValue { index: u32, value: u32 },
    /// 0x82422970's first branch: the leader's ghost asked of the ghost controller (0x824B5740 at 0x82422BA8, with
    /// 0x8241C6E0 as its delegate, 0x82422B70…0x82422B90) instead of the timing ping: the request 0x82432BC0 builds with
    /// the type 2 (`liveevent_ghost`) and `ghost` (+0x2AC, `{2, +0x2AC}` at 0x82422ABC) and `name` (+0x288, 0x823A0BD0
    /// at 0x82422B30), +0x84 set (0x82422B38: a racer). The ride's; its end calls [`LiveEvents::ping`].
    LeaderGhost { ghost: ssx_ridernet_proto::locker::ContentId, name: String },
    /// 0x824291F0's upload: the run's ghost uploaded by the ghost controller's task (0x824B5900, mask bit 2, completion
    /// 0x82428690 → [`LiveEvents::ghost_uploaded`]) with the run's score (+0x308 → the context's +0x50) and the hub's
    /// local user's name (0x82434818) in its user header. The ride hands the recording on once the recorder halts
    /// ([`LiveEvents::ghost_recording`]); the event's time left (+0x3F4 less the time since the ping's answer) is the
    /// manager's.
    UploadGhost { score: u32, name: String },
    /// A TRACK-scope stat's int add (0x82588238 with scope 0): the level's stats store's.
    TrackStat { name: &'static str, n: u32 },
    /// 3.02's heat set-up (TU2 0x82400398 at TU2 0x82400448): message 0x1F9AD76C, the physics manager's pad hold
    /// +0x12F set (TU2 0x82A80D08; `Docs/research/dlc.md` §8.7).
    HeatHold,
    /// 3.02's heat countdown ended in the local state 3 (TU2 0x824018A0 at TU2 0x824019F4): message 0x4669B0A4, +0x12F
    /// cleared and +0x130 set (TU2 0x82A80D18).
    HeatRelease,
    /// 3.02's heat update of `SST` 0 or 1 (TU2 0x823F95C8): the ghost controller's queue renewed (TU2 0x8247FBE0) with
    /// the key {`BLID`, `UID`} of each other member ready to start (TU2 0x82480220), then TU2 0x8247EF48.
    HeatGhosts(Vec<(ssx_ridernet_proto::EntityId, u32)>),
}

impl Message {
    /// The message's receiver is the ride's: the local player's game-state values (0x8236DD70's setters), the leader's
    /// ghost (the ghost controller's 0x824B5740) and the run's ghost upload (its 0x824B5900).
    pub fn reaches_ride(&self) -> bool {
        matches!(
            self,
            Self::PlayerStateValue { .. }
                | Self::LeaderGhost { .. }
                | Self::UploadGhost { .. }
                | Self::HeatHold
                | Self::HeatRelease
                | Self::HeatGhosts(_)
        )
    }
}

/// What a frame of the manager needs from the rest of the game.
pub struct Parts<'a> {
    pub online: &'a mut dyn Online,
    pub values: &'a mut UiValues,
    pub profile: &'a mut Profile,
    pub notifications: &'a Notifications,
    /// The signed-in account (`RiderNet::me`; the hub's local user `FUN_8289E718` / `FUN_825050B0`).
    pub me: Option<&'a SessionUser>,
    /// `FUN_82BEDA70(hub)`: seconds on the hub's clock.
    pub now: u32,
    /// The `ui_drop` class (0x82EACAF0's lookups; the generated drops' collections and counter).
    pub drops: &'a mut dyn drops::UiDrops,
    /// The strings, for the countdown (0x8241D0C0).
    pub loc: &'a mut Localization,
    /// `FUN_825775C0() == 3`: the meta manager's game mode is 3, whose game-mode object is this manager
    /// (`FMMetaManager` +0xF40 + 3 · 4, 0x823833A8).
    pub event_mode: bool,
    /// The friends, whose online ones are the joined post's targets (0x8245B4D8 → 0x82452598).
    pub friends: &'a crate::game::friends::Friends,
    /// The activity manager's wall, whose delete 0x82452F18 the joined post's completion 0x8245A0A0 calls.
    pub wall: &'a mut crate::game::activity::wall::Wall,
}

/// The leader a ride is shown (+0x288 the name, +0x2AC the ghost, +0x2B0 the score; 0x8241D610 resets them to "",
/// -1, -1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leader {
    pub name: String,
    pub ghost: Option<ssx_ridernet_proto::locker::ContentId>,
    pub score: u32,
}

impl Default for Leader {
    fn default() -> Self {
        Leader { name: String::new(), ghost: None, score: brackets::NONE }
    }
}

/// The manager.
#[derive(Debug, Default)]
pub struct LiveEvents {
    pub cache: cache::EventCache,
    /// +0x08: the drop the drop screen showed (0x82426C18: the reset 0x8241D610 gives the handle of key 0, then a
    /// valid handle of the screen's key is copied, `0x82426CC4`…`0x82426CE8`); the join's stat reads its peak.
    pub selected: drops::DropHandle,
    /// +0x20: the record the manager works on, a copy of the event's cache entry (`None`: the constructor's empty
    /// entry, 0x823A2408 through 0x82438340, whose `EID` and `EFEE` are 0).
    pub record: Option<cache::Entry>,
    /// +0x288 … +0x2B0.
    pub leader: Leader,
    /// +0x2B4 … +0x2BC (0x8241D610: 0, -1, 0).
    pub next: brackets::Next,
    pub timing: clock::Timing,
    /// +0x2F0: the game state the last `StateChangedMsg` carried (6 the results).
    pub game_state: i32,
    /// +0x304: the ride's result record (0x82436218, [`ride_end::RideResult`]); `None` from the race start's reset.
    pub result: Option<run::RideResult>,
    /// +0x3F0: the create's state (0 idle, 1 sent, 2 failed).
    pub create_state: i32,
    /// +0x3F8: the ride may spawn (read by 0x82420D18).
    pub ready: bool,
    /// +0x3F9: the ride ended through 0x8242EE98 (cleared at the race start).
    pub ended: bool,
    /// +0x3FA: the ride is charged (`RES`): cleared by the selection and the race start, copied from +0x3FB by a
    /// `doRestart` (the message 0xB0E2239A's 2).
    pub charge: bool,
    /// +0x3FB: the charge latched from the race start (0x8241D4B0) to the ride's end or a cleanup (0x824259D0).
    pub charge_latch: bool,
    /// +0x3FC: the shown event's level is up — set by the level's setup (slot +0x38, 0x82425898 at `0x824258C4`) when
    /// +0x3FD is set, cleared when the level is left (0x824285C0's state 5). While it is set the event's expiry shows
    /// no end message but marks the ride finished (0x8241CBF0) and an event info shows the event's drop screen only
    /// (0x82428790).
    pub in_event_level: bool,
    /// +0x3FD: the event is in the cache and on the screen.
    pub shown: bool,
    /// The `GhostSpawner`'s rows (+0x94) as the roster last installed them ([`Self::build_roster`]), the installs and
    /// the copies into its entries (0x82500DA8 at 0x8242F33C, [`Self::start_ride`]) so far: the level's spawner takes
    /// them before its ride's steps (`GameUi::bigworld_spawner_sync`).
    pub roster_rows: Vec<roster::RacerRow>,
    pub roster_installs: u64,
    pub roster_copies: u64,
    /// +0x3FE: the ending notice is due (set when the hub's status leaves 6, [`Self::state_changed`]; shown and
    /// cleared by 0x8242C018, [`Self::meta_update`]).
    pub ending_notice: bool,
    /// +0x3FF: the mode is online for the notice (the front end's notifications, [`disconnect::FeNotification`];
    /// cleared by a join's success).
    pub notice: bool,
    /// +0x401: the game is paused (0x82422640 / 0x824226D0).
    pub paused: bool,
    /// +0x404: the joined events (decremented by each last call).
    pub joined_count: i32,
    /// The event the last join was answered for, joined or already so (the port's own, for RiderNet's chat: the
    /// manager's record says so only once the ride competes).
    pub(super) entered: Option<EventId>,
    /// The manager's clock (ms, the sum of its frames), which its timers measure.
    pub clock_ms: u64,
    requests: run::Requests,
    /// 0x824291F0's ghost task (0x824B5900 with the mask's bit 2) from its start to its end ([`ghost_task`]).
    pub ghost_task: ghost_task::GhostTask,
    /// The ghost tasks' jobs' `setOwnerGroup` (0x825577E0) until their answers.
    owner_groups: Vec<crate::game::records::upload::OwnerGroup>,
    /// The user session's records 3 and 4 (installed by 0x8242F050; 0x824259D0 clears record 4 only).
    last_call_note: Option<crate::game::notifications::Subscription>,
    over_note: Option<crate::game::notifications::Subscription>,
    /// The executable whose manager this is (`Executable::mounted` when the game's UI is made): 3.02's adds the
    /// head-to-head heat ([`heat`]) and changes the run's XP ([`ride_end::event_xp_302`]).
    pub executable: ssx_physics::executable::Executable,
    /// 3.02's heat fields (+0x43A … +0x450) and its UI values.
    pub heat: heat::Heat,
    /// 3.02's +0x304 / +0x308: the event whose bracket list the manager holds and a copy of the list (TU2 0x823F6B68;
    /// cleared by the constructor at TU2 0x82401FD4), which its run XP takes the run's bracket from (TU2 0x82400A08).
    pub held_brackets: Option<(EventId, Vec<ssx_ridernet_proto::liveevents::BracketInfo>)>,
    /// The local player's `BLN_IsNisReadyLoop` (id 0x75 of the game-state table, the same in 3.02), as the ride last
    /// handed it: what 3.02's TU2 0x82400B70 reads (the values object's bool getter vt+0xC with 0x75).
    pub nis_ready_loop: bool,
    /// The client configuration's `bigworld_enabled` (OnlineManager+0x66A, 0 by the reset 0x8289BE38) as the frame
    /// read it: the gate of every BigWorld hook (0x824226A0, 0x82422730, 0x824227B0, 0x82422910).
    pub bigworld_enabled: bool,
    /// BigWorld's side of the ghost controller: the session and the players it streams ([`bigworld`]).
    pub bigworld: bigworld::BigWorld,
    /// The port's: the event of the record (+0x234) was removed by the service while it was the manager's
    /// ([`Self::removed_notice`]), until the front end tells the rider or the record changes.
    pub removed_ride: Option<EventId>,
    pub watch: watch::Watch,
    pub switch: switch::Switch,
    /// What the manager and the cache posted this frame (taken by the caller).
    pub messages: Vec<Message>,
    /// What the manager did, for the log.
    pub notes: Vec<String>,
}

impl LiveEvents {
    /// One FE update's parts in its order, for a driver without the FE update (`dt` s of the clock and the tick):
    /// [`Self::advance`], [`Self::online_update`], then [`Self::cache_tick`]. With a front end the tick's post also
    /// reaches the globe entity's listener inside it ([`front::cache_tick`]).
    pub fn frame(&mut self, p: &mut Parts<'_>, dt: f32) {
        self.advance(dt);
        self.online_update(p);
        self.cache_tick(p, dt);
    }

    /// `dt` seconds of the manager's clock (the sum of the game's frames: the console's timers read the platform's
    /// millisecond clock, 0x830475B0 → `[0x839119A4]`, which runs whatever the frame state).
    pub fn advance(&mut self, dt: f32) {
        self.clock_ms = self.clock_ms.saturating_add((f64::from(dt.max(0.0)) * 1000.0) as u64);
    }

    /// What reaches the manager and the cache where the answers come in — the online manager's update and the hub's
    /// pump (0x8289C178 → its jobs, 0x82FA66B0 → the scheduler's tick), in every frame state but the loading one: the
    /// notifications records 1 and 2 took (the cache's handlers 0x82417160 / 0x82417058, the brackets handed on to
    /// the ride's and the listener 0x82428738 of their 0xD25AA556), the manager's requests to their answers
    /// ([`Self::poll`]: 0x823CE998 → 0x8289CBA8 → 0x82FA66B0 → 0x82FA7040 → 0x82FA6FF8 → the hub's tick 0x82BF41F8 →
    /// its listeners 0x8359FE00 → the connection's 0x82BF1F50 → 0x82BF1850 → 0x82BF0E30 → 0x82BEFFF8 → the request's
    /// completion 0x82BEEFA0 → the functor, such as the create's 0x8242A300, whose insert 0x82416A70 sets +0x9C3EA at
    /// 0x82416B3C), the ghost task's upload and its `setOwnerGroup` jobs, the records 3 and 4 and the heat's lane. In
    /// the frame states that tick the cache it comes before the tick (0x823D4C80: 0x823CE998 at 0x823D50AC before
    /// 0x82383528 at 0x823D5110; 0x823D5E28: 0x823D5EC4 before 0x823D5F64), so an answer's `DataChanged` is posted in
    /// the frame the answer came ([`Self::cache_tick`]).
    pub fn online_update(&mut self, p: &mut Parts<'_>) {
        if self.cache.removed_note.is_none() {
            self.cache.removed_note = Some(p.notifications.subscribe(lane::REMOVED));
        }
        let posted = self.messages.len();
        self.cache.notifications(&mut self.messages);
        self.ride_removed(posted);
        for b in std::mem::take(&mut self.cache.forwarded) {
            self.ridden_brackets(p, &b);
        }
        self.top_friends(p);
        self.poll(p);
        self.ghost_task_frame(p);
        self.take_notes(p);
        self.heat_notes(p);
    }

    /// The cache's tick (0x82417E68 from 0x82383528 with the FE update's `dt`: in the front end's, the startup and the
    /// loading states after `FMMetaManager_Update`, 0x823D5110 / 0x823D5F64 / 0x823CF664; never in the level's): its
    /// answers, the renewal after a level, the expired events (each 0x10532CE8 at once to the manager's listener
    /// 0x8241CBF0), the change message (+0x9C3EA tested at 0x82418008: set by the answers the online manager's update
    /// handed over before the tick, [`Self::online_update`], such as a create's insert) with the activity manager's
    /// listener of it ([`Self::data_changed`]), the 30-s public query, the event-info sync. True when the tick posted
    /// `DataChanged`.
    pub fn cache_tick(&mut self, p: &mut Parts<'_>, dt: f32) -> bool {
        let posted = self.messages.len();
        let mut f = cache::Frame {
            online: &mut *p.online,
            now: p.now,
            dt,
            clock_ms: self.clock_ms,
            messages: &mut self.messages,
            notifications: p.notifications,
            drops: &mut *p.drops,
            executable: self.executable,
        };
        self.cache.tick(&mut f);
        self.event_expired(p);
        let changed = self.messages[posted..].contains(&Message::DataChanged);
        if changed {
            self.data_changed(p);
        }
        changed
    }

    /// The tick's post of `DataChanged` (0x7DEE556B at 0x82418030, r6 = 0: 0x8263B930 calls each listener inside the
    /// post) to the activity manager's listener 0x82459570 (registered by 0x82460920, 0x824609BC): the main menu's
    /// sponsored events from the cache ([`crate::game::activity::sponsored::Sponsored::data_changed`]) with the
    /// localised `TXT_MAINMENU_SPONSOREDEVENT` (0x824596D4). The tick's part after the post — the 30-s public query
    /// (0x82418034…0x82418118: the request sent, +0x9C3E8 set, the timer 30) and the event-info sync 0x82417B78 — changes
    /// nothing the listener reads (the entries, their presentations, +0x9C3E9), so it runs when the tick returns, after
    /// the expired events' listener ([`Self::event_expired`]: their posts come before it in the tick).
    fn data_changed(&mut self, p: &mut Parts<'_>) {
        let text = p.loc.text("TXT_MAINMENU_SPONSOREDEVENT");
        p.wall.sponsored.data_changed(&self.cache, &text);
        let held = p.wall.sponsored.entries().len();
        self.notes.push(format!("0x7DEE556B → 0x82459570: the sponsored events, {held} element(s)"));
    }
}

impl LiveEvents {
    /// The manager's handler 0x8241CBF0 (registered by 0x8242F360) of each message 0x10532CE8 the cache posted
    /// ([`Message::Expired`]): when the event did not end during the ride (+0x3FC clear) in game mode 3 (0x825775C0)
    /// and had players (+0x10 above 0, unsigned) and a pot (+0x8 above 0, `cmpdi`), UI 0x1AC `LIVEEVENT_Ended_Message`
    /// = `TXT_GLOBAL_EVENT_END_MESSAGE` (0x8256AB68) with the pot as currency with the symbol (0x8256C670, the 64-bit
    /// form), the drop's localised title (`TRCK` through 0x82EACAF0 → 0x82EAC3E8 → 0x8256A878) and the players
    /// (0x8256B950); then, when the event ended during the ride (+0x3FC set) in game mode 3 and the message's `EID` is
    /// the record's (+0x234; 0 without a record), UI 0x169 `LIVEEVENT_IsEventFinished` set (`0x8241CD5C`…`0x8241CDB4`).
    fn event_expired(&mut self, p: &mut Parts<'_>) {
        let record = self.event();
        for m in &self.messages {
            let Message::Expired { track, event, pool, players } = *m else { continue };
            // Docs/architecture/ridernet-events.md §2.7
            // PORT(choice): a removed event's expiry shows no end message (it did not end with its pot shared, it was
            // withdrawn); the console had no withdrawal.
            let removed = self.cache.was_removed(event);
            if !self.in_event_level && p.event_mode && players > 0 && pool > 0 && !removed {
                let pot = p.loc.currency(pool, true);
                // PORT(choice): a drop without a title key (no `ui_drop` of `TRCK`, or none of its `ge_drop`) shows an
                // empty name: the console read the key from the zeroed default record (0x82365400 → 0x82EAA0D8), a null
                // pointer that the localisation's lookup 0x8256A878 reads through; `TRCK` comes from the service, so it
                // is checked here.
                let drop = p.drops.title(track.0).map(|key| p.loc.text(key)).unwrap_or_default();
                let riders = p.loc.abbreviated_int(players);
                let text = p.loc.text("TXT_GLOBAL_EVENT_END_MESSAGE");
                let args = [FormatArg::Str(&pot), FormatArg::Str(&drop), FormatArg::Str(&riders)];
                p.values.set_str(ui::ENDED_MESSAGE, format_positional(&text, &args));
            }
            if self.in_event_level && p.event_mode && record == Some(event) {
                p.values.set_bool(ui::IS_EVENT_FINISHED, true);
            }
        }
    }

    /// The manager's handler 0x82428738 (registered by 0x8242F360 from its constructor 0x8242F708) of each message
    /// 0xD25AA556 the cache posted: when the record's `EID` (+0x234; 0 without a record) is the message's, 0x82425F88
    /// with the record and the message's brackets.
    fn top_friends(&mut self, p: &mut Parts<'_>) {
        let Some(record) = self.record.as_ref() else { return };
        for m in &self.messages {
            if let Message::Brackets { event, brackets } = m
                && *event == record.event
            {
                top_friends::publish(p.values, p.loc, &p.friends.names, record, Some(brackets));
            }
        }
    }
}

impl LiveEvents {
    /// The removals of this frame's notices (from `posted` on): one of the record's event (+0x234) leaves the ride's
    /// notice due ([`Self::removed_notice`]); the notice of an event the record no longer is goes.
    fn ride_removed(&mut self, posted: usize) {
        let record = self.event();
        for m in self.messages.get(posted..).unwrap_or_default() {
            if let Message::EventRemoved { event } = *m
                && record == Some(event)
            {
                self.removed_ride = Some(event);
                self.notes.push(format!("liveevents: the record's event {} was removed", event.get()));
            }
        }
        if self.removed_ride.is_some() && self.removed_ride != record {
            self.removed_ride = None;
        }
    }

    /// Whether the rider is to be told now that the event of the ride was removed: the record's event was removed
    /// ([`Self::ride_removed`]) and its level is up with its gameplay on (+0x3FC, and +0x3FF which the front end's
    /// `EnterGameplay` sets in game mode 3); true once, the notice then taken. A removal before the gameplay waits for
    /// it; one of an event the record no longer is goes.
    // Docs/architecture/ridernet-events.md §2.7
    // PORT(choice): a ride in a withdrawn event ends with the port's message (`popups/ava_event_removed.pop`), then the
    // gameplay's quit for a disconnection (`go_to_quit_stage_for_disconnection`, the drop screen after it); the
    // console had no withdrawal.
    pub fn removed_notice(&mut self) -> bool {
        if self.removed_ride.is_some() && self.removed_ride != self.event() {
            self.removed_ride = None;
        }
        if self.removed_ride.is_none() || !self.in_event_level || !self.notice {
            return false;
        }
        self.removed_ride = None;
        true
    }
}
