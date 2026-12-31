//! The chat layer over a level's HUD and its pause and results (`views/ava_chat.json`, provider `avachat`): the newest
//! lines, each one run of text ("[channel] name: message"; the server's own lines as "Server", the server's refusals of
//! the player's lines as notices with a bar), a line fading after a while, unless the entry or the quick chat is open,
//! or a pause or results screen has the player's time; the entry (`TextRequest` for this provider: T on a PC keyboard
//! types into the layer's own line or opens the on-screen keyboard, as the player set it; "Type a message" in the quick
//! chat opens the on-screen one), the pad's quick chat (`views/ava_quickchat.json`, provider `avaquickchat`). Lines of a
//! muted player are not shown; a line is checked by the wire's rule before it is sent, and after a flood notice the
//! player's lines wait for the wait the server named.
//!
//! RiderNet's chat (`crate::game::ridernet_chat`: the room of a Global Event or of a head-to-head heat) is shown by the
//! same layer and written through the same entry and quick chat. So is its chat outside the ride
//! (`crate::game::ridernet_social`: the Global room, the friends, whispers, events shared as cards), over a ride and in
//! the menus, where the layer is a drawer at the right of which nothing is drawn while it is closed: there, on the pause
//! and on the results the screen's own prompts name its key ([`crate::game::port`]'s `chat_prompt`). A line of another
//! player can be picked: its popup ([`people`]) has what one player can do with another.
//!
//! Every line belongs to a channel ([`channels`]) and names it; with more than one on offer the open chat has their
//! tabs, and Tab on a PC keyboard or the pad's bumpers switch the one written to.
// Docs/research/chat-ux.md; Docs/research/ui.md §27.3, §35.1

pub mod cards;
pub mod channels;
pub mod commands;
mod example;
pub mod people;
pub mod rows;

use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};

use ssx_core::chat::within;
use ssx_net_proto::chat::{MAX_CHAT_CHARS, QUICK_LINES};
use ssx_ridernet_proto::association::MemberId;
use ssx_ridernet_proto::chat::{self as room_chat, LineRef};
use ssx_ridernet_proto::liveevents::EventId;
use ssx_ridernet_proto::social::{Address, Person, Say, SendRequest};

use self::channels::{Channel, Channels};
use self::commands::Command;
use self::rows::{LineId, Row, View};
use super::{Body, ChatIn, ChatOut, Sender};
use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::event_riders::glue::others;
use crate::game::event_riders::said::Said;
use crate::game::fe::ava::chat_settings::ChatSettings;
use crate::game::fe::ava::hud_layout::input::Device;
use crate::game::fe::ava::keyboard::{self, LineKey, Outcome, Requester, TextInput, TextRequest};
use crate::game::fe::ava::social::{Out, Partner};
use crate::game::fe::screens::id;
use crate::game::fe::{ActionParam, FeEnv, FrontEnd};
use crate::game::loc::Localization;
use crate::game::word_filter;
use crate::geom::RectF;

pub const DP: &str = "dp_ava_chat";
pub const DP_QUICK: &str = "dp_ava_quickchat";
pub const DP_QUICK_ITEMS: &str = "dp_ava_quickchat_items";
pub const DP_QUICK_INDEX: &str = "dp_ava_quickchat_items_index";
/// The provider's name (the keyboard's requester).
pub const PROVIDER: &str = "avachat";
/// The nav events that load and unload the layer, and the quick chat (the overlay's).
pub const ENABLE: &str = "ava_chat_enable";
pub const DISABLE: &str = "ava_chat_disable";
pub const QUICK_OPEN: &str = "ava_quickchat_open";
pub const QUICK_CLOSE: &str = "ava_quickchat_close";

/// The ViewMap layer the chat layer's view loads on (`views/ava_chat.json`'s `layer`).
// PORT(choice): the chat layer is the disc's login banner's (`LAYER_LOGINBANNER`, depth 8: over the HUD, the screens and
// the dock, under the leaderboard, the event's timer and the popups), whose only view `loginbanner` belongs to EA's
// sign-in, which the port never loads; a layer holds one view (`ux.view.Layer.ChangeView` loads a second one in place
// of the first), and the layers of the views a level or an event's screen has (the HUD's, the event timer's) are
// taken: on `LAYER_HUD` the chat's rows were published and never drawn in a level. The original has no chat.
pub const LAYER: &str = "LAYER_LOGINBANNER";

/// Rows of the open chat (the player types, picks a quick line, or is on the pause or the results), and over a ride.
// PORT(choice): 8 and 4 rows of the newest lines, a line of a ride at most two rows long, at the left of the
// 1280 x 720 stage from x 96, the HUD's own left edge (hud.gfx: `mcTimePanel` at (96, 54), `mcInGameNotification` at
// (96, 61)), 363 px wide, and down to y 500: under the time panel, whose third line ends at y 148, over the trick combo,
// whose number's glow begins at y 527, and left of the rider and of the notices in the middle; beside the pause and the
// results, whose rows and panels end at x 830 and 748, at the right. The console had no text chat.
pub const ROWS: usize = 8;
pub const IDLE_ROWS: usize = 4;
const RIDE_LINES: u8 = 2;
/// Rows of the drawer in the menus, the room above its foot, and the feed's foot there and over a ride.
// Docs/research/chat-ux.md
// PORT(choice): the menus' chat is a drawer at the right, x 830 to 1193 of the 1280 x 720 stage and up to y 60 (inside
// the TV-safe area, clear of the menus' own column at the left), with about 18 rows; closed nothing of it is drawn (the
// screen's prompt bar names its key). On RiderNet's home and friends page the port's box of the Global Events stands in
// that corner (`views/ava_feedevents.json`: x 876, on the home 794, to 1170, y 484 to 634): there the chat's foot
// is above it, at y 474, and the top stays. The console had no text chat.
const MENU_ROWS: usize = 22;
const TOP_MENU: f64 = 70.0;
const BOTTOM_MENU_OVER_EVENTS: f64 = 474.0;
const BOTTOM: f64 = 504.0;
const BOTTOM_MENU: f64 = 630.0;
/// A line's last seconds on the layer, in which it fades (how long it stays: [`super::super::chat_settings::LineTime`]).
// PORT(choice): half a second, short enough that a fading line is not read with effort. The console had no text chat.
const FADE_SECONDS: f64 = 0.5;
/// How long the chat's keys are named when the layer comes over a HUD, and when a wait for the start begins.
// PORT(choice): 5 s, then nothing of the chat is drawn until a line comes. The console had no text chat.
const HINT_SECONDS: f64 = 5.0;
/// Characters of a name before the ellipsis.
// PORT(choice): 16, so that a long name leaves the line its room. The console had no text chat.
const NAME_CHARS: usize = 16;
/// The room above the feed's foot, and while the session's banner (y 226 to 272) is up.
const HEIGHT: f64 = 292.0;
const HEIGHT_UNDER_BANNER: f64 = 216.0;
/// The feed's width, and the open panel's margin over and under its lines (`views/ava_chat.json`).
const WIDTH: f64 = 363.0;
const PANEL_MARGIN: f64 = 6.0;
/// The widest strip behind a line (its text field's 351 and the field's margin, 10, on both sides), the room between two
/// rows and a line's height per point of its text (DIN Engschrift in the view's field: 21.5, 24.0 and 28.5 pixels
/// measured at 18, 20 and 24 points).
const LINE_WIDTH: f64 = 371.0;
const ROW_GAP: f64 = 2.7;
const LINE_HEIGHT: f64 = 1.2;
/// The entry counts the characters left from here, and warns from there.
// PORT(choice): the last 40, the last 10 in the warning colour. The console had no text chat.
const COUNTED: usize = 40;
const WARNED: usize = 10;
/// The quick chat's items after the quick lines, in RiderNet's chat: a line to pick (its writer's popup, its event), the
/// player's event to share.
const QUICK_PICK: u8 = QUICK_LINES + 1;
const QUICK_SHARE: u8 = QUICK_LINES + 2;
/// Lines kept for the rows (Page Up and Page Down go through them).
// PORT(choice): 100, as Minecraft keeps. The console had no text chat.
pub const KEPT: usize = 100;
/// The kept lines of who is at the event at most ([`Chat::riders`]).
// Docs/research/ui.md §35.4
// PORT(choice): 20 of the 100, the older ones go first, so a busy event's comings and goings never push out what the
// players wrote. The console had no text chat.
const RIDERS_KEPT: usize = 20;
// resources (net6)
/// Client mods a notice names (the rest counted), and the characters of each name it shows.
// PORT(choice): three names of at most 32 characters keep the notice within about two of the layer's rows (a package
// name has at most 64); tuning: what players of phase 6's servers ask for; the game has no chat.
pub const MODS_NAMED: usize = 3;
pub const MOD_NAME_CHARS: usize = 32;

/// The quick-chat lines' strings, by index (the wire's index, `QUICK_LINES` of them).
pub const QUICK_KEYS: [&str; QUICK_LINES as usize] = [
    "TXT_AVA_QUICK_1",
    "TXT_AVA_QUICK_2",
    "TXT_AVA_QUICK_3",
    "TXT_AVA_QUICK_4",
    "TXT_AVA_QUICK_5",
    "TXT_AVA_QUICK_6",
    "TXT_AVA_QUICK_7",
    "TXT_AVA_QUICK_8",
];

/// A kept line as the layer shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// The channel it came on (none: a notice of the port's own).
    pub channel: Option<Channel>,
    pub name: String,
    /// As it came, for the screen's characters alone.
    pub text: String,
    /// The text with its bad words masked, where it has any ([`Line::masked`]).
    pub masked: Option<String>,
    /// Its sender's key id (a player's line: the mute's key, RiderNet's lines' the account behind it; none for the server's lines and
    /// the notices).
    pub from: Option<[u8; 8]>,
    /// The same as a RiderNet account, for a RiderNet line.
    pub who: Option<Person>,
    /// The player's own.
    pub own: bool,
    /// The front end's time it came.
    pub at: f64,
    /// A line of a RiderNet room: which one, and whether it can be reported (a typed line of another player).
    pub room: Option<(LineRef, bool)>,
    /// Who is at the event, came or went ([`Chat::riders`]): the row's text is made of it as it is shown.
    pub riders: Option<Said>,
}

impl Line {
    /// The text as a player sees it who has the filter on (`filter`) or off.
    // PORT(choice): the one place where a line becomes display text: a report names the line, so the staff reads the
    // original, and nothing sent or kept changes. A player's own lines are masked too, as the others see them. The
    // console had no text chat.
    pub fn shown(&self, filter: bool) -> &str {
        self.masked.as_deref().filter(|_| filter).unwrap_or(&self.text)
    }

    /// The line with what the filter shows for it, made once as the line is kept (here and in
    /// `crate::game::fe::ava::social`): a player's or a server's, not a notice of the port's own.
    pub fn masked(mut self) -> Self {
        if !self.name.is_empty()
            && let Cow::Owned(masked) = word_filter::mask(&self.text)
        {
            self.masked = Some(masked);
        }
        self
    }
}

/// The pad's way into the quick chat.
// PORT(choice): the D-pad's left under the standard controls, which read no D-pad in a ride; the classic ones steer and
// prewind with it and leave no button of the pad unread but the left stick's, which is easy to click while steering:
// it opens the chat when held for 0.4 s with the stick upright the whole time (under the ±0.4 at which the menus read
// it as the D-pad, 0x82576760), since the classic controls spin and flip with that stick in the air and a player
// pushing it hard clicks it (a tester, 2026-12-30: the chat came up during tricks); so does it for the one who watches
// a ride with the D-pad. On the pause and the results, whose lists may read the D-pad, the held stick in either. The
// console had no text chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PadKey {
    #[default]
    DpadLeft,
    StickHeld,
}

/// Seconds the left stick is held for [`PadKey::StickHeld`].
pub const STICK_HELD_SECONDS: f32 = 0.4;

/// Quick Join's key on a PC keyboard, as the card and the prompt bar name it.
// PORT(choice): F1. The key must join while the entry is open too, where every letter, digit and sign is text, Enter
// sends, Tab switches the channel, Escape closes and the arrows, Home, End, Delete and the Page keys move or edit: of
// the keys that type nothing Home shows the frame times and F9 the scripts' monitor, and F2 to F8, F10 to F12 and
// Insert are promised to the packages (`bindKey`: keys the game never reads). F1 skips a movie, and while one plays
// there is no chat. On a pad it is a short click of the left stick: `controllermap.cfg` names no stick click, so no
// screen of the console's reads one; the right stick's is taken (the search of the server browser and of the Mods
// lists, the coarse step of the HUD layout), the left one's is the chat's own when held. The console had no text chat.
pub const JOIN_KEY: &str = "F1";
/// Seconds within which a click of the left stick is let go to be [`JOIN_KEY`]'s; a longer one is on its way to
/// [`STICK_HELD_SECONDS`] and does nothing.
// PORT(choice): a quarter of a second, and only with the stick upright (under the ±0.4 at which the menus read it as
// the D-pad, 0x82576760): neither a hold let go too soon nor a click while the stick steers a menu joins an event. The
// console had no text chat.
pub const STICK_CLICK_SECONDS: f32 = 0.25;

/// What the left stick's click asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickPress {
    /// Let go at once: Quick Join.
    Clicked,
    /// Held: the quick chat.
    Held,
}

/// The left stick's click over the frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StickClick {
    seconds: f32,
    down: bool,
    tilted: bool,
}

impl StickClick {
    /// A frame of `dt` seconds: the click is `down` at its end (`pressed`: it went down in it, even if it is up again),
    /// the stick is `tilted`.
    pub fn step(&mut self, down: bool, pressed: bool, tilted: bool, dt: f32) -> Option<StickPress> {
        let was = *self;
        if !down && !was.down && !pressed {
            return None;
        }
        self.tilted |= tilted;
        if down {
            self.down = true;
            self.seconds += dt.max(0.0);
            let held = !self.tilted && was.seconds < STICK_HELD_SECONDS && self.seconds >= STICK_HELD_SECONDS;
            return held.then_some(StickPress::Held);
        }
        let tilted = self.tilted;
        *self = StickClick::default();
        (!tilted && was.seconds < STICK_CLICK_SECONDS).then_some(StickPress::Clicked)
    }
}

/// The device of a press the front end read: the prompts name its keys from now on.
pub fn pressed(fe: &mut FrontEnd, device: Option<u8>) {
    if let Some(device) = device.and_then(Device::of_press) {
        fe.ava.session.chat.device = Some(device);
    }
}

/// The chat's own key was pressed, on the pad or on the PC keyboard (keys the front end does not read).
pub fn key_of(fe: &mut FrontEnd, pad: bool) {
    fe.ava.session.chat.device = Some(if pad { Device::Pad } else { Device::Keyboard });
}

/// The prompts name the pad's keys: the last press was the pad's; before any press, when there is a pad.
pub fn names_pad(fe: &FrontEnd) -> bool {
    fe.ava.session.chat.device.map_or_else(|| fe.pads.connected.contains(&true), |d| d == Device::Pad)
}

/// What the screen's own prompt bar says of the chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prompts {
    /// The key that opens it, with the lines not read.
    pub chat: Option<u32>,
    /// Quick Join's.
    pub join: bool,
    pub pad: bool,
}

impl Prompts {
    pub fn any(self) -> bool {
        self.chat.is_some() || self.join
    }
}

/// The prompts for the screen that is up: in the menus and beside the pause and the results; the chat's own not while
/// the player writes in it.
// PORT(choice): the key is named where the screen names its own keys, in its prompt bar, and nowhere else on it; the
// lines not read are a number after it while there are any. The console had no text chat.
pub fn prompts(fe: &FrontEnd) -> Prompts {
    let (s, chat) = (&fe.ava.session, &fe.ava.session.chat);
    if !chats(fe) || !chat.up || !(chat.menu || chat.beside) {
        return Prompts::default();
    }
    let writes = chat.asked || s.quick.active || s.quick.mode.is_some();
    let unread = fe.ava.social.unread.seen(fe.ava.options.kept.chat.shared_events).total();
    Prompts { chat: (!writes).then_some(unread), join: chat.active && chat.shown.join.is_some(), pad: names_pad(fe) }
}

/// What the layer shows.
#[derive(Clone, Debug, Default, PartialEq)]
struct Shown {
    rows: Vec<Row>,
    /// The open chat ([`ROWS`] rows, a panel behind them): the player writes, or the layer is beside a screen.
    open: bool,
    foot: Foot,
    beside: bool,
    menu: bool,
    /// The box of the Global Events stands at the drawer's foot.
    over_events: bool,
    /// The channels' tabs, the one written to marked (with one channel: none), and the lines not read in each.
    tabs: Vec<(Channel, bool, u32)>,
    /// How many others are at the event or on the server, under the tabs while the ride's is open.
    here: Option<u32>,
    /// Whom the whisper's channel writes to.
    partner: String,
    /// The line picked in the open chat, and the events shown whole.
    picked: Option<LineId>,
    /// Enter on the picked line joins its event.
    picked_joins: bool,
    /// The event Quick Join's key goes to, and whether that key is the pad's.
    join: Option<EventId>,
    pad: bool,
    cards: BTreeMap<EventId, cards::Card>,
    settings: ChatSettings,
    banner: String,
    viewing: super::viewing::Viewing,
    guide: Option<super::viewing::Guide>,
}

impl Shown {
    /// The feed's foot and the room above it.
    fn room(&self) -> (f64, f64) {
        let bottom = match (self.menu, self.over_events) {
            (true, true) => BOTTOM_MENU_OVER_EVENTS,
            (true, false) => BOTTOM_MENU,
            (false, _) => BOTTOM,
        };
        let height = match (self.menu, self.banner.is_empty()) {
            (true, _) => bottom - TOP_MENU,
            (false, true) => HEIGHT,
            (false, false) => HEIGHT_UNDER_BANNER,
        };
        (bottom, height)
    }

    /// The most the closed chat draws over a ride at its text size: the line that names its keys, and over it as many of
    /// at most four rows of one or two lines as fit the room (`feed`: from the newest up). Where four rows of two lines
    /// do not fit, some of one line can fill more of it than those of two alone. (A key line that wraps, which it does at
    /// those sizes alone, takes a line from a row: the highest sum stays.)
    fn lines(&self) -> RectF {
        let (bottom, height) = self.room();
        let line = LINE_HEIGHT * f64::from(self.settings.text_size.points());
        let high = |rows: usize, lines: usize| rows as f64 * ROW_GAP + lines as f64 * line;
        let most = usize::from(RIDE_LINES);
        // (the newest row shows whether it fits or not)
        let newest = high(2, 1 + most);
        let drawn = (1..=IDLE_ROWS)
            .flat_map(|rows| (rows..=rows * most).map(move |lines| (rows, lines)))
            .map(|(rows, lines)| high(rows + 1, lines + 1))
            .filter(|drawn| *drawn <= height)
            .fold(newest, f64::max);
        rect(LINE_WIDTH, bottom - drawn, bottom)
    }

    /// The most the open chat's panel takes.
    fn panel(&self) -> RectF {
        let (bottom, height) = self.room();
        rect(WIDTH, bottom - height - PANEL_MARGIN, bottom + PANEL_MARGIN)
    }
}

/// From the feed's left side.
fn rect(width: f64, top: f64, bottom: f64) -> RectF {
    RectF::new(0.0, top as f32, width as f32, bottom as f32)
}

/// The chat over a ride's HUD, where the HUD layout places it (`crate::game::fe::ava::hud_layout`): the most its lines
/// and, while it is open, its panel take (pixels of the view's `mcBox`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverRide {
    pub lines: RectF,
    pub panel: Option<RectF>,
}

/// The layer's last row.
#[derive(Clone, Debug, Default, PartialEq)]
enum Foot {
    #[default]
    Nothing,
    /// The line being typed, its caret in it; the characters left; whether any is typed; whether a row on the screen can
    /// be picked (another player's line, a shared event).
    Entry { channel: Option<Channel>, text: String, left: usize, empty: bool, picks: bool },
    /// The prompt that names the chat's keys over a ride.
    Hint(PadKey),
}

/// A line's writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Player([u8; 8]),
    Own,
    Server,
    /// The port itself (the server's refusals, the entry's checks): no name, in the secondary colour.
    Notice,
}

/// The chat layer's state.
#[derive(Default)]
pub struct Chat {
    /// The layer's view is loaded.
    pub active: bool,
    /// The layer's nav state is on (the session's level is up).
    pub up: bool,
    pub lines: VecDeque<Line>,
    /// The channels there are, and the one the player writes to.
    pub channels: Channels,
    /// The player's lines for the hosts, each with its channel ([`Chat::take_out`]).
    out: Vec<(Channel, ChatOut)>,
    /// The keyboard serves this provider's request.
    pub asked: bool,
    /// The rows must be made again (a line came, a mute changed).
    pub dirty: bool,
    /// What was published last.
    shown: Shown,
    /// The ride is before its start (the host's word: the start sequence, a heat's wait and countdown).
    pub waiting: bool,
    /// The layer is beside the pause or the results of the level instead of over its HUD.
    pub beside: bool,
    /// The layer is over the menus: the drawer.
    pub menu: bool,
    /// The entry comes back once the list beside it is closed, or the line is sent (the drawer stays open until the
    /// player closes it).
    pub again: bool,
    /// The line picked with the entry's Up and Down.
    pub picked: Option<LineId>,
    /// The display is 4:3: no room beside a screen ([`Self::stands`]).
    pub narrow: bool,
    /// Something else reads the D-pad's left (the host's word: the classic controls, the one who watches a ride).
    pub dpad_taken: bool,
    /// Rows the player went back through the kept lines.
    back: usize,
    /// A line left with Escape, the next entry's text.
    draft: String,
    /// The characters typed when a line was picked last.
    typed: usize,
    /// The entry closed for what else the picked line has (its player's popup), not with Enter.
    more: bool,
    /// The device of the player's last press, whose keys the prompts name.
    device: Option<Device>,
    /// The screen's own prompt bar shows the chat's prompts (`crate::game::port::chat_prompt`).
    pub in_bar: bool,
    /// The front end's time until which the chat's keys are named, and whether the start was waited for.
    hint_until: f64,
    waited: bool,
}

/// The quick chat's state.
#[derive(Default)]
pub struct Quick {
    pub active: bool,
    /// What the list shows instead of the quick lines.
    pub mode: Option<people::Mode>,
    /// The player has an event to share (as the list was opened).
    shares: bool,
}

impl Chat {
    /// The player's lines for the host of `channels`, in order.
    pub fn take_out(&mut self, channels: &[Channel]) -> Vec<(Channel, ChatOut)> {
        let (theirs, rest) = std::mem::take(&mut self.out).into_iter().partition(|(c, _)| channels.contains(c));
        self.out = rest;
        theirs
    }

    fn send(&mut self, line: ChatOut) {
        if let Some(to) = self.channels.current() {
            self.out.push((to.channel, line));
        }
    }

    /// The channel written to is one of RiderNet's.
    fn on_ridernet(&self) -> bool {
        self.channels.current().is_some_and(|o| o.channel.is_ridernet())
    }

    fn keep(&mut self, line: Line) {
        let line = line.masked();
        if self.lines.len() == KEPT {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
        // (a player reading older lines keeps their place)
        self.back = if self.back > 0 { (self.back + 1).min(KEPT) } else { 0 };
        self.dirty = true;
    }

    /// The pad's way into the quick chat now.
    pub fn pad_key(&self) -> PadKey {
        if self.dpad_taken || self.beside || self.menu { PadKey::StickHeld } else { PadKey::DpadLeft }
    }

    /// The chat stands open beside the pause or the results without being asked for.
    // PORT(choice): not on a 4:3 display, whose picture is 960 wide on the stage: the results' standings leave 176 px
    // there and the chat's panel is 363; it comes when the player opens it, over the screen as the keyboard does. The
    // console had no text chat.
    fn stands(&self) -> bool {
        self.beside && !self.narrow
    }

    /// The chat is open on the screen.
    pub fn is_open(&self) -> bool {
        self.active && self.shown.open
    }

    #[cfg(test)]
    pub(in crate::game) fn rows_shown(&self) -> usize {
        self.shown.rows.len()
    }

    /// The chat as it was published last, while it is over a ride's HUD (or the HUD layout screen's example): none beside
    /// the pause and the results and in the menus, whose places are those screens'.
    pub fn over_ride(&self) -> Option<OverRide> {
        if !self.active || self.shown.beside || self.shown.menu {
            return None;
        }
        Some(OverRide { lines: self.shown.lines(), panel: self.shown.open.then(|| self.shown.panel()) })
    }

    /// The event Quick Join's key goes to now: of a card on the screen, which names the key; with the chat closed only
    /// while the screen's bar names it.
    pub fn join(&self) -> Option<EventId> {
        self.shown.join.filter(|_| self.active && self.up && (self.shown.open || self.in_bar))
    }

    /// A line of a RiderNet room in the order of the room's lines, once (an entry's answer repeats what was pushed).
    fn keep_room(&mut self, line: Line) {
        let Some((id, _)) = line.room else { return self.keep(line) };
        let number = |l: &Line| l.room.map(|(r, _)| r.line);
        if self.lines.iter().any(|l| number(l) == Some(id.line)) {
            return;
        }
        if self.lines.len() == KEPT {
            self.lines.pop_front();
        }
        // (after every notice said before it: only a room's later line goes behind it)
        let later = self.lines.iter().position(|l| number(l).is_some_and(|n| n > id.line));
        let at = later.unwrap_or(self.lines.len());
        self.lines.insert(at, line.masked());
        self.dirty = true;
    }

    /// The staff removed a line: gone from the kept ones.
    pub fn remove_room(&mut self, line: u64) {
        self.lines.retain(|l| l.room.is_none_or(|(r, _)| r.line != line));
        self.dirty = true;
    }

    /// A notice of the port's own (the server's refusals, the entry's checks).
    pub fn notice(&mut self, text: String, at: f64) {
        self.keep(Line {
            channel: None,
            name: String::new(),
            text,
            masked: None,
            from: None,
            who: None,
            own: false,
            at,
            room: None,
            riders: None,
        });
    }

    /// A line of the ride's `channel` about who is at the event: who was there, came or went. Who was there is told
    /// once: a connection that enters the room again takes the place of the one before.
    pub fn riders(&mut self, channel: Channel, said: Said, at: f64) {
        if said.what.is_there() {
            self.lines.retain(|l| !l.riders.as_ref().is_some_and(|s| s.what.is_there()));
        }
        if self.lines.iter().filter(|l| l.riders.is_some()).count() >= RIDERS_KEPT
            && let Some(oldest) = self.lines.iter().position(|l| l.riders.is_some())
        {
            self.lines.remove(oldest);
        }
        self.keep(Line {
            channel: Some(channel),
            name: String::new(),
            text: String::new(),
            masked: None,
            from: None,
            who: None,
            own: false,
            at,
            room: None,
            riders: Some(said),
        });
    }
}

/// A name's or a line's text as the chat shows it: the fonts' characters, `<`, `>` and `&` as typed (the feed's rows
/// escape them, a list's cells are plain text), at most `max` characters (the wire's cap, asserted again where it is
/// shown).
fn spoken(fe: &FrontEnd, text: &str, max: usize) -> String {
    crate::game::fe::ava::spoken(&crate::game::fe::ava::cut(text, max), fe.ava.glyphs.as_ref())
}

/// The host's lines and refusals of this frame.
pub fn receive(fe: &mut FrontEnd, loc: &mut Localization, items: Vec<ChatIn>) {
    let now = fe.time;
    for item in items {
        match item {
            ChatIn::Line { from, body } => {
                let text = match body {
                    Body::Text(t) => spoken(fe, &t, MAX_CHAT_CHARS),
                    Body::Quick(i) => QUICK_KEYS.get(usize::from(i)).map(|k| loc.text(k)).unwrap_or_default(),
                };
                let (name, key) = match from {
                    Sender::Player { name, key_id } => {
                        (spoken(fe, &name, ssx_net_proto::name::MAX_PLAYER_NAME_CHARS), Some(key_id))
                    }
                    Sender::Server => (loc.text("TXT_AVA_CHAT_SERVER"), None),
                };
                let own = key.is_some_and(|k| fe.ava.session.players.iter().any(|p| p.own && p.key_id == k));
                fe.ava.session.chat.keep(Line {
                    channel: Some(Channel::Server),
                    name,
                    text,
                    masked: None,
                    from: key,
                    who: None,
                    own,
                    at: now,
                    room: None,
                    riders: None,
                });
            }
            ChatIn::Flood { wait_ms } => {
                flood(fe, loc, &[Channel::Server], u32::from(wait_ms));
            }
            ChatIn::Disabled => {
                if let Some(server) = fe.ava.session.chat.channels.get_mut(Channel::Server) {
                    server.enabled = Some(false);
                }
                let text = loc.text("TXT_AVA_CHAT_OFF");
                fe.ava.session.chat.notice(text, now);
            }
            // resources (net6)
            ChatIn::ModsOff { names, whole } => {
                let more = names.len().saturating_sub(MODS_NAMED);
                let more = (more > 0).then(|| loc.format("TXT_AVA_CHAT_MODS_MORE", &[&more.to_string()]));
                let listed = mods_named(&names, |n| spoken(fe, n, MOD_NAME_CHARS), more);
                let key = if whole { "TXT_AVA_CHAT_MODS_OFF" } else { "TXT_AVA_CHAT_MODS_SIM_OFF" };
                let text = loc.format(key, &[&listed]);
                fe.ava.session.chat.notice(text, now);
            }
            // operation (net4b): the operator's mute (the line was not sent to anyone)
            ChatIn::Muted { until, reason } => {
                let mut text = match until {
                    Some(until) => loc.format("TXT_AVA_CHAT_MUTED", &[&spoken(fe, &until, 32)]),
                    None => loc.text("TXT_AVA_CHAT_MUTED_FOREVER"),
                };
                if !reason.is_empty() {
                    text = format!("{text}: {}", spoken(fe, &reason, MAX_CHAT_CHARS));
                }
                fe.ava.session.chat.notice(text, now);
            }
        }
    }
}

/// The player's line came too soon on `channels`, which count together: the next one there waits, and a notice says how
/// long.
pub fn flood(fe: &mut FrontEnd, loc: &mut Localization, channels: &[Channel], wait_ms: u32) {
    let (now, wait) = (fe.time, f64::from(wait_ms) / 1000.0);
    for channel in channels {
        if let Some(o) = fe.ava.session.chat.channels.get_mut(*channel) {
            o.hold_until = o.hold_until.max(now + wait);
        }
    }
    let text = loc.format("TXT_AVA_CHAT_FLOOD", &[&format!("{:.0}", wait.ceil().max(1.0))]);
    fe.ava.session.chat.notice(text, now);
}

/// A RiderNet account's key among the mutes: its id's bytes.
pub fn account_key(id: ssx_ridernet_proto::EntityId) -> [u8; 8] {
    id.get().to_be_bytes()
}

/// A line of the RiderNet room `line.room` (`own`: the player's own).
pub fn receive_room(fe: &mut FrontEnd, loc: &mut Localization, line: &room_chat::RoomLine, own: bool) {
    let (at, typed) = (fe.time, matches!(line.line.body, room_chat::Body::Text(_)));
    let text = match &line.line.body {
        room_chat::Body::Text(t) => spoken(fe, t, room_chat::MAX_LINE_CHARS),
        room_chat::Body::Quick(i) => QUICK_KEYS.get(usize::from(*i)).map(|k| loc.text(k)).unwrap_or_default(),
    };
    let name = spoken(fe, line.line.name.as_str(), ssx_net_proto::name::MAX_PLAYER_NAME_CHARS);
    let id = LineRef { room: line.room, line: line.line.line };
    let from = Some(account_key(line.line.from));
    let who = Some(Person { entity: line.line.from, name: line.line.name.clone() });
    let channel = if line.room.heat.is_some() { Channel::Heat } else { Channel::Event };
    fe.ava.session.chat.keep_room(Line {
        channel: Some(channel),
        name,
        text,
        masked: None,
        from,
        who,
        own,
        at,
        room: Some((id, typed && !own)),
        riders: None,
    });
}

// resources (net6)
/// The first [`MODS_NAMED`] names as `shown` shows them, then `more` (the rest counted), comma-separated.
fn mods_named(names: &[String], shown: impl Fn(&str) -> String, more: Option<String>) -> String {
    let listed: Vec<String> = names.iter().take(MODS_NAMED).map(|n| shown(n)).chain(more).collect();
    listed.join(", ")
}

/// Why the player cannot send a line now (a notice), or `None`.
fn refusal(fe: &FrontEnd, loc: &mut Localization) -> Option<String> {
    let to = fe.ava.session.chat.channels.current()?;
    if to.enabled == Some(false) {
        return Some(loc.text(if to.channel.is_ridernet() { "TXT_AVA_RNCHAT_OFF" } else { "TXT_AVA_CHAT_OFF" }));
    }
    let wait = to.hold_until - fe.time;
    (wait > 0.0).then(|| loc.format("TXT_AVA_CHAT_FLOOD", &[&format!("{:.0}", wait.ceil().max(1.0))]))
}

/// The chat has a channel: a session's, a RiderNet room's or RiderNet's outside the ride.
pub fn chats(fe: &FrontEnd) -> bool {
    fe.ava.session.chats() || fe.ava.social.on
}

/// The layer came over a HUD: the ride's channel is written to (with none, Global), and in a ride with a chat of its own
/// the chat's keys are named for a while.
pub fn over_hud(fe: &mut FrontEnd, now: f64) {
    let own = fe.ava.session.own_channel().is_some();
    let chat = &mut fe.ava.session.chat;
    chat.channels.first();
    (chat.back, chat.dirty) = (0, true);
    chat.hint_until = if own { now + HINT_SECONDS } else { 0.0 };
}

/// The ride's own channel, then RiderNet's outside it.
pub(crate) fn offer(fe: &mut FrontEnd) {
    let mut channels: Vec<Channel> = fe.ava.session.own_channel().into_iter().collect();
    channels.extend(fe.ava.social.channels());
    fe.ava.session.chat.dirty |= fe.ava.session.chat.channels.offer(&channels);
}

/// Whispers go to `partner` from now on, on the channel of their own.
pub fn whisper_to(fe: &mut FrontEnd, partner: Partner) {
    fe.ava.social.partner = Some(partner);
    offer(fe);
    let chat = &mut fe.ava.session.chat;
    chat.channels.select(Channel::Whisper);
    chat.dirty = true;
}

/// A line of the player's on the channel written to: to that channel's host, or to the service.
fn send(fe: &mut FrontEnd, line: ChatOut) {
    let Some(channel) = fe.ava.session.chat.channels.current().map(|o| o.channel) else { return };
    let to = match channel {
        Channel::Server | Channel::Event | Channel::Heat => return fe.ava.session.chat.send(line),
        Channel::Global => Address::Global,
        Channel::Friends => Address::Friends,
        Channel::Whisper => match &fe.ava.social.partner {
            Some(partner) => Address::Whisper(partner.member.clone()),
            None => return,
        },
    };
    let body = match line {
        ChatOut::Text(text) => room_chat::Body::Text(text),
        ChatOut::Quick(index) => room_chat::Body::Quick(index),
    };
    fe.ava.social.out.push(Out::Say(SendRequest { to, say: Say::Line(body) }));
}

/// A typed line, its spaces at the ends trimmed: what it asks ([`commands`]), or a line to the channel written to.
fn send_text(fe: &mut FrontEnd, env: &mut FeEnv, raw: &str) {
    let text = raw.trim_matches(' ');
    if text.is_empty() {
        return;
    }
    let on_server = fe.ava.session.chat.channels.current().is_some_and(|o| o.channel == Channel::Server);
    let names = people::names(fe);
    let line = match commands::read(text, &names.iter().map(String::as_str).collect::<Vec<_>>()) {
        Command::Line(line) => line,
        // (a dedicated server may have words of its own)
        Command::Unknown if on_server => text,
        Command::Unknown => return say(fe, env, "TXT_AVA_CHAT_COMMANDS"),
        Command::Event => {
            cards::share(fe, env);
            return;
        }
        Command::Report => return people::open_lines(fe, env, true),
        Command::To(to, line) => {
            let to = if to == Channel::Server { fe.ava.session.own_channel() } else { Some(to) };
            if !to.is_some_and(|to| fe.ava.session.chat.channels.select(to)) {
                return say(fe, env, "TXT_AVA_CHAT_NO_CHANNEL");
            }
            line
        }
        Command::Whisper(..) if !(fe.ava.social.on && fe.ava.social.whispers) => {
            return say(fe, env, "TXT_AVA_CHAT_NO_CHANNEL");
        }
        Command::Whisper(Some(name), line) => {
            let shown = spoken(fe, name.as_str(), ssx_net_proto::name::MAX_PLAYER_NAME_CHARS);
            whisper_to(fe, Partner { member: MemberId::Name(name), name: shown });
            line
        }
        Command::Whisper(None, line) => match fe.ava.social.partner.clone() {
            Some(partner) => {
                whisper_to(fe, partner);
                line
            }
            None => return say(fe, env, "TXT_AVA_CHAT_NO_CHANNEL"),
        },
    };
    if !line.is_empty() {
        send_line(fe, env, line);
    }
}

/// A notice of the string `key`.
fn say(fe: &mut FrontEnd, env: &mut FeEnv, key: &str) {
    let (now, text) = (fe.time, env.loc.text(key));
    fe.ava.session.chat.notice(text, now);
}

/// A line by the wire's rule: sent, or a notice why not.
fn send_line(fe: &mut FrontEnd, env: &mut FeEnv, text: &str) {
    let loc = &mut *env.loc;
    if let Some(why) = refusal(fe, loc) {
        let now = fe.time;
        fe.ava.session.chat.notice(why, now);
        return;
    }
    match within(text, max_chars(fe)) {
        Ok(t) => {
            fe.note(format!("chat: a line of {} characters sent", t.chars().count()));
            send(fe, ChatOut::Text(t.to_string()));
        }
        Err(e) => {
            fe.note(format!("chat: the line is not sent: {e}"));
            let now = fe.time;
            let text = loc.text("TXT_AVA_CHAT_UNSENDABLE");
            fe.ava.session.chat.notice(text, now);
        }
    }
}

/// The characters a line may have on the channel written to.
fn max_chars(fe: &FrontEnd) -> usize {
    if fe.ava.session.chat.on_ridernet() { room_chat::MAX_LINE_CHARS } else { MAX_CHAT_CHARS }
}

/// A question of the menus is on the screen, or the HUD layout screen: its keys are the player's, the chat opens once it
/// is answered or closed.
fn asks(fe: &FrontEnd) -> bool {
    fe.ava.hud.open || fe.ava.session.chat.menu && !fe.popups.stack.is_empty()
}

/// The entry for a line, typed on a PC keyboard into the layer's own line (`line`: T) or on the on-screen keyboard (the
/// quick chat's first item): refused with a notice when the chat is
/// off or holds; whether it opens.
pub fn open_text(fe: &mut FrontEnd, env: &mut FeEnv, line: bool) -> bool {
    if !chats(fe) || !fe.ava.session.chat.up || fe.ava.session.chat.asked || fe.ava.session.quick.active || asks(fe) {
        return false;
    }
    if let Some(why) = refusal(fe, env.loc) {
        let now = fe.time;
        fe.ava.session.chat.notice(why, now);
        return false;
    }
    let req = TextRequest {
        requester: Requester::Provider(PROVIDER),
        title: if fe.ava.session.chat.on_ridernet() { "TXT_AVA_RNCHAT_TITLE" } else { "TXT_AVA_CHAT_TITLE" }.into(),
        max_len: max_chars(fe),
        initial: std::mem::take(&mut fe.ava.session.chat.draft).chars().take(max_chars(fe)).collect(),
        line,
        ..TextRequest::default()
    };
    match keyboard::request(fe, env, req) {
        Ok(()) => {
            let chat = &mut fe.ava.session.chat;
            (chat.asked, chat.dirty, chat.picked, chat.again) = (true, true, None, false);
            true
        }
        Err(e) => {
            fe.note(format!("chat: the keyboard is not free: {e}"));
            false
        }
    }
}

/// The pad's quick chat ([`PadKey`]): refused as [`open_text`].
pub fn open_quick(fe: &mut FrontEnd, env: &mut FeEnv) -> bool {
    let s = &fe.ava.session;
    if !chats(fe) || !s.chat.up || s.chat.asked || s.quick.active || fe.ava.keyboard.active || asks(fe) {
        return false;
    }
    if let Some(why) = refusal(fe, env.loc) {
        let now = fe.time;
        fe.ava.session.chat.notice(why, now);
        return false;
    }
    fe.ava.session.quick.shares = cards::own_event(fe, env).is_some();
    env.nav_events.push(QUICK_OPEN.into());
    true
}

/// The layer goes (the HUD hidden, the level left, the session over): an open entry is withdrawn as cancelled and the
/// quick chat closed, so that neither outlives what they were for (and the ride's pads come back with them).
pub fn close_entries(fe: &mut FrontEnd, env: &mut FeEnv) {
    fe.ava.session.chat.again = false;
    if std::mem::take(&mut fe.ava.session.chat.asked) && keyboard::withdraw(fe, env, PROVIDER) {
        fe.ava.session.chat.draft = std::mem::take(&mut fe.ava.keyboard.left);
        fe.note("chat: the entry is withdrawn (the layer goes)");
    }
    fe.ava.session.quick.mode = None;
    if fe.ava.session.quick.active {
        env.nav_events.push(QUICK_CLOSE.into());
        fe.note("chat: the quick chat closes (the layer goes)");
    }
}

/// The entry or the quick chat is open: the host holds the ride's pads and keys.
pub fn held(fe: &FrontEnd) -> bool {
    let s = &fe.ava.session;
    chats(fe) && (s.quick.active || (s.chat.asked && fe.ava.keyboard.active))
}

/// One FE update: the channels there are, the keyboard's answer, the rows made again when they change (a line came or
/// aged out, a mute, the entry opened or closed).
pub fn update(fe: &mut FrontEnd, env: &mut FeEnv) {
    offer(fe);
    // (the HUD layout screen shows its example without a chat too)
    if !chats(fe) && !fe.ava.hud.open {
        return;
    }
    if fe.ava.session.chat.asked
        && let Some(outcome) = keyboard::take_result(fe, PROVIDER)
    {
        let (line, left) = (fe.ava.keyboard.line, std::mem::take(&mut fe.ava.keyboard.left));
        let chat = &mut fe.ava.session.chat;
        let picked = chat.picked.take();
        (chat.asked, chat.dirty, chat.back) = (false, true, 0);
        match (outcome, picked) {
            // (Enter on a picked line: the text stays for the entry that comes back)
            (Outcome::Done(text), Some(id)) => {
                let more = std::mem::take(&mut chat.more);
                (chat.draft, chat.again) = (text, line);
                picked_line(fe, env, id, more);
            }
            (Outcome::Done(text), None) => {
                chat.again = line && chat.menu && !text.trim_matches(' ').is_empty();
                send_text(fe, env, &text);
            }
            (Outcome::Cancelled, _) => chat.draft = left,
        }
    }
    // (the answered entry's view goes a few frames after its answer)
    let quick = &fe.ava.session.quick;
    let free = fe.ava.keyboard.free() && !quick.active && quick.mode.is_none() && !asks(fe);
    if fe.ava.session.chat.again && !fe.ava.session.chat.asked && free {
        fe.ava.session.chat.again = false;
        open_text(fe, env, true);
    }
    // the entry's keys for the chat: the channel, the older lines, the line to pick; typing lets that go
    let keys = std::mem::take(&mut fe.ava.keyboard.line_keys);
    if fe.ava.session.chat.asked {
        let chat = &mut fe.ava.session.chat;
        if chat.typed != fe.ava.keyboard.text.len() {
            (chat.typed, chat.picked) = (fe.ava.keyboard.text.len(), None);
        }
        for key in keys {
            if key == LineKey::More && fe.ava.session.chat.picked.is_some() {
                fe.ava.session.chat.more = true;
                keyboard::text_input(fe, env, TextInput::Enter);
                break;
            }
            line_key(fe, key);
        }
        fe.ava.keyboard.picking = fe.ava.session.chat.picked.is_some();
    }
    let waits = fe.ava.session.waits() && fe.ava.session.own_channel().is_some();
    if fe.ava.session.chat.up && waits && !fe.ava.session.chat.waited {
        fe.ava.session.chat.hint_until = fe.time + HINT_SECONDS;
    }
    fe.ava.session.chat.waited = waits;
    let show = show(fe, env);
    let chat = &mut fe.ava.session.chat;
    if show.open && fe.ava.social.read(chat.channels.current().map(|o| o.channel)) {
        chat.dirty = true;
    }
    if chat.active && (std::mem::take(&mut chat.dirty) || show != chat.shown) {
        let changed = (show.rows.len() != chat.shown.rows.len()).then_some(show.rows.len());
        chat.shown = show;
        if let Some(n) = changed {
            fe.note(format!("chat: {n} rows shown"));
        }
        fe.publish.push(DP.into());
    }
}

/// The lines the open chat has on the channel written to.
fn open_lines(fe: &FrontEnd) -> (View, Vec<rows::Kept<'_>>) {
    let view = View::Open(fe.ava.session.chat.channels.current().map(|o| o.channel));
    (view, rows::of_view(rows::read(fe), view))
}

/// Enter on the picked line `id`, or Right (`more`).
// PORT(choice): Enter does what the line is there for: a shared event that can be joined is joined at once, any other
// line opens its player's popup; Right opens the popup of either, one key from an event to its player's profile, mute,
// block and report. Right is the caret's again once no line is picked. The console had no text chat.
fn picked_line(fe: &mut FrontEnd, env: &mut FeEnv, id: LineId, more: bool) {
    let row = fe.ava.session.chat.shown.rows.iter().find(|r| r.id == Some(id));
    let event = row.and_then(|r| r.card);
    match cards::joins(fe, env, event).filter(|_| !more) {
        Some(event) => {
            fe.ava.session.chat.again = false;
            fe.note(format!("chat: Enter on the card of event {}", event.get()));
            cards::quick_join(fe, event);
        }
        None => {
            people::open_line(fe, env, id);
        }
    }
}

/// A key of the entry's own line besides its text.
fn line_key(fe: &mut FrontEnd, key: LineKey) {
    // (the number under the tabs takes a row's place)
    let most = open_lines(fe).1.len().saturating_sub(ROWS - usize::from(here(fe).is_some()));
    let chat = &mut fe.ava.session.chat;
    match key {
        LineKey::Next | LineKey::Previous => {
            chat.channels.switch(key == LineKey::Next);
            (chat.back, chat.picked) = (0, None);
            // (a text typed for a channel of longer lines stays; it takes no more)
            fe.ava.keyboard.max_len = max_chars(fe);
        }
        LineKey::Older => chat.back = (chat.back + 1).min(most),
        LineKey::Newer => chat.back = chat.back.saturating_sub(1),
        LineKey::More => {}
        // the line of another player above or below, among those on the screen; at their top the older ones come
        LineKey::Up | LineKey::Down => {
            let ids: Vec<LineId> = chat.shown.rows.iter().filter_map(|r| r.id).collect();
            let at = chat.picked.and_then(|p| ids.iter().position(|id| *id == p));
            chat.picked = match (key, at) {
                (LineKey::Up, None) => ids.last().copied(),
                (LineKey::Up, Some(0)) => {
                    chat.back = (chat.back + 1).min(most);
                    ids.first().copied()
                }
                (LineKey::Up, Some(k)) => ids.get(k - 1).copied(),
                (_, Some(k)) => ids.get(k + 1).copied(),
                (_, None) => None,
            };
        }
    }
}

/// How many others are where the ride's channel is written to, while it is: at the event, in the heat, on the server.
// Docs/research/ui.md §35.4
// PORT(choice): a line of its own under the tabs, not a number behind the tab's name: there a number is the lines not
// read. The console had no text chat.
fn here(fe: &FrontEnd) -> Option<u32> {
    let s = &fe.ava.session;
    let writes = s.quick.active || s.chat.asked;
    let ride = s.chat.channels.current().is_some_and(|o| o.channel.is_ride());
    if writes && ride { others(fe) } else { None }
}

/// What the layer shows now.
fn show(fe: &FrontEnd, env: &mut FeEnv) -> Shown {
    let (s, settings) = (&fe.ava.session, fe.ava.options.kept.chat);
    let (chat, social) = (&s.chat, &fe.ava.social);
    if fe.ava.hud.open {
        return example::shown(env, settings, chat.pad_key());
    }
    let writes = s.quick.active || chat.asked;
    let k = &fe.ava.keyboard;
    let open = writes || chat.stands();
    let how = rows::How { times: settings.times, filter: settings.word_filter };
    let mut rows = if (chat.beside || chat.menu) && !open {
        Vec::new()
    } else if open {
        let ((view, lines), count) = (open_lines(fe), if chat.menu { MENU_ROWS } else { ROWS });
        rows::visible(&lines, view, (count, f64::INFINITY), chat.back, fe.time, how)
    } else {
        let view = View::Ride(settings.ride_lines);
        let lines = rows::of_view(rows::read(fe), view);
        rows::visible(&lines, view, (IDLE_ROWS, settings.line_time.seconds()), 0, fe.time, how)
    };
    // (a player muted since is not named)
    let hides = |k: &[u8; 8]| s.muted(k) || social.hides(k);
    for said in rows.iter_mut().filter_map(|r| r.riders.as_mut()) {
        said.leave_out(hides);
    }
    // (the player's own card is there to be joined alone)
    for row in rows.iter_mut().filter(|r| r.by == By::Own && cards::joins(fe, env, r.card).is_none()) {
        row.id = None;
    }
    let picked = rows.iter().find(|r| r.id.is_some() && r.id == chat.picked);
    let picked_joins = picked.is_some_and(|r| cards::joins(fe, env, r.card).is_some());
    let foot = if chat.asked && k.active && k.line {
        let left = k.max_len.saturating_sub(k.text.len());
        let channel = chat.channels.current().map(|o| o.channel);
        let picks = rows.iter().any(|r| r.id.is_some());
        Foot::Entry { channel, text: k.field(), left, empty: k.text.is_empty(), picks }
    } else if !writes && fe.time < chat.hint_until && !chat.beside && !chat.menu {
        Foot::Hint(chat.pad_key())
    } else {
        Foot::Nothing
    };
    let tabs = chat.channels.tabs().into_iter().filter(|_| writes);
    let join = match open {
        true => cards::offered(fe, env, Some(&rows)),
        false if chat.menu || chat.beside => cards::offered(fe, env, None),
        false => None,
    };
    let unread = social.unread.seen(settings.shared_events);
    Shown {
        cards: if open { cards::whole(fe, env, &rows) } else { BTreeMap::new() },
        join,
        pad: names_pad(fe),
        rows,
        open,
        foot,
        beside: chat.beside,
        menu: chat.menu,
        over_events: chat.menu && fe.event_join.strip_up && fe.event_join.strip.shown,
        tabs: tabs.map(|(c, on)| (c, on, if on { 0 } else { unread.count(c) })).collect(),
        here: here(fe),
        partner: social.partner.as_ref().map(|p| p.name.clone()).unwrap_or_default(),
        picked: chat.picked,
        picked_joins,
        settings,
        banner: s.banner.clone(),
        viewing: s.viewing.clone(),
        guide: s.guide,
    }
}

/// Where the layer is on the front end's screen: over a level's HUD (`false`), beside its pause or its results (`true`),
/// or nowhere.
// PORT(choice): the pause and the results leave the picture's right half free, and that is when players have both hands
// for the chat. The console had no text chat.
pub fn place(fe: &FrontEnd) -> Option<bool> {
    match fe.screen {
        id::HUD => Some(false),
        id::PAUSE | id::RESULTS | id::LIVE_EVENT_RESULTS | id::EXPLORE_RESULTS => Some(true),
        _ => None,
    }
}

/// The chat's colours.
// PORT(choice): other players' names the disc's silver blue (`hud.gfx`, #addee0), the player's own name the pale yellow
// the HUD's positions list gives the player's row, the notices a grey blue, the ride's channel the menus' cyan
// (`activityfeed.gfx`, #8af2f9); on a strip of #061722 at 80 % over white snow each has a contrast above 5.6:1. No red:
// the trick combo has it. The console had no text chat.
const TEXT: &str = "#ffffff";
const OTHER: &str = "#addee0";
const OWN: &str = "#ffffa6";
const NOTICE: &str = "#b4c4cc";
const WARNING: &str = "#ffb870";
/// A card's button and its event's name.
const BUTTON: &str = "#8af2f9";

/// The name's colour.
fn colour(by: By) -> &'static str {
    match by {
        By::Own => OWN,
        By::Player(_) => OTHER,
        By::Server | By::Notice => NOTICE,
    }
}

/// A channel's tag in its colour, with the space after it; nothing for none.
fn tag(loc: &mut Localization, channel: Option<Channel>) -> String {
    let Some(channel) = channel else { return String::new() };
    let name = crate::author::escape(&loc.text(channel.name_key()));
    format!("<font color=\"{}\">[{name}]</font> ", channel.colour())
}

/// The channel written to as its tab and the entry name it: a whisper's by the player it goes to.
fn to_name(loc: &mut Localization, channel: Channel, partner: &str) -> String {
    match channel {
        Channel::Whisper => loc.format("TXT_AVA_CHAT_TO", &[&short_name(partner)]),
        _ => loc.text(channel.name_key()),
    }
}

/// A name as a line shows it: at most [`NAME_CHARS`] characters, then an ellipsis; its isolate marks are no characters
/// of it and stay around what is left.
fn short_name(name: &str) -> String {
    let plain = crate::text::isolate::strip(name);
    if plain.chars().count() <= NAME_CHARS {
        return name.to_string();
    }
    let cut = format!("{}\u{2026}", plain.chars().take(NAME_CHARS).collect::<String>().trim_end());
    if plain == name { cut } else { crate::text::isolate::wrap(&cut) }
}

/// An item of the layer's feed (`crate::author::FeedDef`).
#[derive(Clone, Debug, Default, PartialEq)]
struct Item {
    /// The text's size in points.
    size: u8,
    head: String,
    body: String,
    tail: String,
    lines: u8,
    alpha: u8,
    strip: u8,
    bar: &'static str,
    foot: bool,
    /// It stands over the lines and stays when they need the room (the tabs, the number of the riders).
    top: bool,
    /// The line being typed.
    entry: bool,
}

/// A number of lines not read.
pub(crate) fn counted(n: u32) -> String {
    if n > 99 { "99+".into() } else { n.to_string() }
}

/// The string that names the empty entry's keys: with a line picked Enter's, else those the player may need, the picking
/// one while there is a line on the screen to pick.
// PORT(choice): one line of the entry (351 px of the chat's 363) for the keys: with the menus' Tab and the Up that picks
// a line the text no longer has room for Enter, which every entry of a line sends with. The arrow key is named in words:
// neither of the disc's font libraries has an arrow (gfxfontlib.gfx, na and jp: no code of U+2190 to U+21FF). The
// console had no text chat.
fn entry_keys(picked: bool, menu: bool, picks: bool) -> &'static str {
    match (picked, menu, picks) {
        (true, ..) => "TXT_AVA_CHAT_ENTRY_PICKED",
        (false, true, true) => "TXT_AVA_CHAT_ENTRY_MENU_LINES",
        (false, true, false) => "TXT_AVA_CHAT_ENTRY_MENU",
        (false, false, true) => "TXT_AVA_CHAT_ENTRY_LINES",
        (false, false, false) => "TXT_AVA_CHAT_ENTRY",
    }
}

/// The layer's rows as its feed reads them, from the top.
fn items(loc: &mut Localization, shown: &Shown) -> Vec<Item> {
    let strip = if shown.open { 0 } else { shown.settings.background.percent() };
    let whole = |head: String, body: String| Item { head, body, alpha: 100, strip, ..Item::default() };
    let mut out = Vec::new();
    if !shown.tabs.is_empty() {
        // (the open one in its colour and brackets, another with the number of its lines not read)
        let tab = |(channel, on, unread): &(Channel, bool, u32)| {
            let name = crate::author::escape(&to_name(loc, *channel, &shown.partner));
            match (*on, *unread) {
                (true, _) => format!("<font color=\"{}\">[{name}]</font>", channel.colour()),
                (false, 0) => name,
                (false, n) => format!("{name} <font color=\"{}\">{}</font>", channel.colour(), counted(n)),
            }
        };
        let tabs: Vec<String> = shown.tabs.iter().map(tab).collect();
        let head = format!("<font color=\"{NOTICE}\">{}</font>", tabs.join("   "));
        out.push(Item { top: true, ..whole(head, String::new()) });
    }
    if let Some(n) = shown.here {
        let count = loc.currency(n.into(), false);
        let text = loc.format("TXT_AVA_RIDERS_HERE", &[&count]);
        let head = format!("<font color=\"{NOTICE}\">");
        out.push(Item { top: true, tail: "</font>".into(), ..whole(head, text) });
    }
    for r in &shown.rows {
        let text = r.riders.as_ref().map(|said| said.text(loc).unwrap_or_default());
        let mut item = whole(String::new(), text.unwrap_or_else(|| r.text.clone()));
        (item.alpha, item.lines) = (r.alpha, if shown.open { 0 } else { RIDE_LINES });
        if r.by == By::Notice {
            item.head = format!("<font color=\"{NOTICE}\">");
            (item.tail, item.bar) = ("</font>".into(), "mcNotice");
        } else {
            let name = crate::author::escape(&short_name(&r.name));
            item.head = format!("{}<font color=\"{}\">{name}:</font> ", tag(loc, r.channel), colour(r.by));
            if let Some(card) = r.card.and_then(|event| shown.cards.get(&event)) {
                item.body = loc.text("TXT_AVA_CARD_SHARED");
                let key = match r.card == shown.join {
                    true if shown.pad => Some(loc.text("TXT_AVA_CHAT_KEY_STICK")),
                    joined => joined.then(|| JOIN_KEY.to_string()),
                };
                item.tail = cards::markup(loc, card, key.as_deref(), [TEXT, NOTICE, BUTTON]);
                item.bar = "mcCard";
            }
            item.entry = r.id.is_some() && r.id == shown.picked;
        }
        if !r.time.is_empty() {
            item.head = format!("<font color=\"{NOTICE}\">{}</font> {}", r.time, item.head);
        }
        out.push(item);
    }
    match &shown.foot {
        Foot::Nothing => {}
        Foot::Entry { channel, text, left, empty, picks } => {
            let to = channel.map(|c| {
                let name = crate::author::escape(&to_name(loc, c, &shown.partner));
                format!("<font color=\"{}\">[{name}]</font> ", c.colour())
            });
            let mut item = whole(format!("{}&gt; ", to.unwrap_or_default()), text.clone());
            (item.bar, item.foot, item.entry) = (channel.map_or("", Channel::bar), true, true);
            if *empty {
                let picked = shown.rows.iter().find(|r| r.id.is_some() && r.id == shown.picked);
                let card = picked.filter(|_| shown.picked_joins).map(|r| r.by == By::Own);
                let join = loc.text("TXT_AVA_CARD_JOIN");
                let keys = crate::author::escape(&match card {
                    Some(true) => loc.format("TXT_AVA_CHAT_ENTRY_PICKED_OWN", &[&join]),
                    Some(false) => loc.format("TXT_AVA_CHAT_ENTRY_PICKED_CARD", &[&join]),
                    None => loc.text(entry_keys(shown.picked.is_some(), shown.menu, *picks)),
                });
                item.tail = format!("<font color=\"{NOTICE}\">{keys}</font>");
            } else if *left <= COUNTED {
                let colour = if *left <= WARNED { WARNING } else { NOTICE };
                item.tail = format!("  <font color=\"{colour}\">{left}</font>");
            }
            out.push(item);
        }
        Foot::Hint(key) => {
            let text = loc.text(match key {
                PadKey::DpadLeft => "TXT_AVA_CHAT_HINT",
                PadKey::StickHeld => "TXT_AVA_CHAT_HINT_STICK",
            });
            let mut item = whole(format!("<font color=\"{NOTICE}\">"), text);
            (item.tail, item.foot) = ("</font>".into(), true);
            out.push(item);
        }
    }
    let size = shown.settings.text_size.points();
    for item in &mut out {
        item.size = size;
        item.head = format!("<font color=\"{TEXT}\">{}", item.head);
        item.tail.push_str("</font>");
    }
    out
}

/// The layer comes with the session's level: the launch's notice ([`super::Session::launch_notice`]) is said now, so
/// that its time on the layer ([`LINE_SECONDS`]) starts when it can be seen, not at the launch before the load.
pub fn level_shown(fe: &mut FrontEnd, now: f64) {
    if let Some(text) = fe.ava.session.launch_notice.take() {
        fe.ava.session.chat.notice(text, now);
    }
    over_hud(fe, now);
}

/// The layer moves over the HUD (`beside` false) or beside a screen of the level; `narrow`: the display is 4:3.
pub fn set_beside(fe: &mut FrontEnd, beside: bool, narrow: bool) {
    let chat = &mut fe.ava.session.chat;
    chat.dirty |= chat.narrow != narrow;
    chat.narrow = narrow;
    if chat.beside != beside || chat.menu {
        (chat.beside, chat.menu, chat.dirty, chat.back) = (beside, false, true, 0);
        if fe.ava.session.quick.active {
            fe.publish.extend([DP_QUICK.into(), DP_QUICK_ITEMS.into()]);
        }
    }
}

/// The layer over the menus: Global is written to there until the player switches.
pub fn set_menu(fe: &mut FrontEnd, narrow: bool) {
    let chat = &mut fe.ava.session.chat;
    chat.narrow = narrow;
    if !chat.menu {
        (chat.menu, chat.beside, chat.dirty, chat.back) = (true, false, true, 0);
        chat.channels.select(Channel::Global);
    }
}

pub fn activate(fe: &mut FrontEnd) {
    fe.ava.session.chat.active = true;
    fe.ava.session.chat.dirty = true;
    fe.note(format!("chat: the layer's view is up ({} lines kept)", fe.ava.session.chat.lines.len()));
}

pub fn deactivate(fe: &mut FrontEnd) {
    fe.ava.session.chat.active = false;
    // (the view that comes next starts with nothing, not with what this one showed: the HUD layout screen's example)
    fe.ava.session.chat.shown = Shown::default();
}

pub fn quick_activate(fe: &mut FrontEnd) {
    fe.ava.session.quick.active = true;
    fe.ava.session.chat.dirty = true;
    fe.publish.extend([DP_QUICK.into(), DP_QUICK_ITEMS.into(), DP_QUICK_INDEX.into()]);
}

pub fn quick_deactivate(fe: &mut FrontEnd) {
    fe.ava.session.quick.active = false;
    fe.ava.session.quick.mode = None;
    fe.ava.session.chat.dirty = true;
}

/// The rows of the quick chat's own list, each with the number its pick sends: the on-screen keyboard (not for a ride
/// under way), the quick lines, on RiderNet's channels a line to pick and the player's event to share.
fn quick_rows(fe: &FrontEnd, shares: bool) -> Vec<u8> {
    let first = u8::from(!fe.ava.session.pad_types());
    let ridernet = fe.ava.session.chat.on_ridernet();
    let more = [(QUICK_PICK, !fe.ava.session.chat.lines.is_empty() || ridernet), (QUICK_SHARE, ridernet && shares)];
    (first..=QUICK_LINES).chain(more.into_iter().filter_map(|(n, there)| there.then_some(n))).collect()
}

/// The quick chat's actions: an item ([`quick_rows`], or one of the list's [`people::Mode`]), the other channel, or
/// close (a question goes back to the popup it came from).
pub fn quick_action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str, param: &ActionParam) {
    match action {
        "A_AvaQuickChat" => {
            let n = param.number;
            if !(n.is_finite() && (0.0..=f64::from(u8::MAX)).contains(&n)) {
                return;
            }
            let n = n as u8;
            if fe.ava.session.quick.mode.is_some() {
                return people::pick(fe, env, usize::from(n));
            }
            if n == QUICK_PICK {
                return people::open_lines(fe, env, false);
            }
            env.nav_events.push(QUICK_CLOSE.into());
            if n == QUICK_SHARE {
                cards::share(fe, env);
            } else if n > QUICK_LINES {
                // no such row
            } else if n == 0 && fe.ava.session.pad_types() {
                // the quick chat closes first; the keyboard opens over the HUD
                fe.ava.session.quick.active = false;
                open_text(fe, env, false);
            } else if n == 0 {
                // the ride began while the list was open
            } else if let Some(why) = refusal(fe, env.loc) {
                let now = fe.time;
                fe.ava.session.chat.notice(why, now);
            } else {
                fe.note(format!("chat: quick line {} sent", n - 1));
                send(fe, ChatOut::Quick(n - 1));
            }
        }
        "A_AvaQuickChatChannel" | "A_AvaQuickChatChannelBack" if fe.ava.session.quick.mode.is_none() => {
            fe.ava.session.chat.channels.switch(action == "A_AvaQuickChatChannel");
            fe.ava.session.chat.dirty = true;
            fe.publish.extend([DP_QUICK.into(), DP_QUICK_ITEMS.into()]);
        }
        "A_AvaQuickChatClose" if people::back(fe, env) => {}
        "A_AvaQuickChatClose" => env.nav_events.push(QUICK_CLOSE.into()),
        _ => {}
    }
}

/// The open chat has its panel under whatever it shows: the tabs and how many are here stand on it with no line too
/// (beside a screen nothing while there is nothing to show).
fn has_panel(shown: &Shown, items: &[Item]) -> bool {
    shown.open && (shown.menu || !items.is_empty())
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx, loc: &mut Localization, dp: &str) -> Option<Value> {
    match dp {
        DP => {
            let shown = &fe.ava.session.chat.shown;
            let o = Value::Object(cx.new_object());
            let items = items(loc, shown);
            let panel = has_panel(shown, &items);
            let mut rows = Vec::new();
            for i in items {
                let row = Value::Object(cx.new_object());
                for (key, text) in [("head", &*i.head), ("body", &*i.body), ("tail", &*i.tail), ("bar", i.bar)] {
                    let _ = cx.set_member(&row, key, Value::str(text));
                }
                for (key, n) in [("size", i.size), ("lines", i.lines), ("alpha", i.alpha), ("strip", i.strip)] {
                    let _ = cx.set_member(&row, key, Value::Number(f64::from(n)));
                }
                let _ = cx.set_member(&row, "foot", Value::Bool(i.foot));
                let _ = cx.set_member(&row, "top", Value::Bool(i.top));
                let _ = cx.set_member(&row, "entry", Value::Bool(i.entry));
                rows.push(row);
            }
            let rows = Value::Object(cx.new_array(rows));
            let _ = cx.set_member(&o, "lines", rows);
            let _ = cx.set_member(&o, "bPanel", Value::Bool(panel));
            // (standing beside a screen it ends under its lines: the entry's place below them is empty until one opens)
            let _ = cx.set_member(&o, "bPanelRows", Value::Bool(shown.beside && shown.tabs.is_empty()));
            let beside = shown.beside || shown.menu || fe.ava.session.standings.is_some();
            let _ = cx.set_member(&o, "bBeside", Value::Bool(beside));
            // the open panel a little darker than the strips
            let alpha = shown.settings.background.percent().saturating_add(8).min(100);
            let _ = cx.set_member(&o, "panelAlpha", Value::Number(f64::from(alpha)));
            let banner = &shown.banner;
            let (bottom, height) = shown.room();
            let _ = cx.set_member(&o, "bottom", Value::Number(bottom));
            let _ = cx.set_member(&o, "height", Value::Number(height));
            let _ = cx.set_member(&o, "banner", Value::str(banner));
            let _ = cx.set_member(&o, "bBanner", Value::Bool(!banner.is_empty()));
            let viewing = &shown.viewing;
            let card = viewing.card.clone().unwrap_or_default();
            let kind = if card.kind.is_empty() { String::new() } else { loc.text(card.kind) };
            let place = loc.text("TXT_AVA_SPECTATE_PLACE");
            for (key, text) in [
                ("viewing", &viewing.title),
                ("cardName", &card.name),
                ("cardInitials", &card.initials),
                ("cardRider", &card.rider),
                ("cardPlaceLabel", &place),
                ("cardPlace", &card.place),
                ("cardResultLabel", &kind),
                ("cardResult", &card.result),
            ] {
                let _ = cx.set_member(&o, key, Value::str(text));
            }
            let _ = cx.set_member(&o, "bCard", Value::Bool(viewing.card.is_some()));
            for (field, key) in super::viewing::GUIDE_LABELS {
                let _ = cx.set_member(&o, field, Value::str(&loc.text(key)));
            }
            let guide = shown.guide;
            for (field, camera, pad, _) in super::viewing::GUIDES {
                let _ = cx.set_member(&o, field, Value::Bool(guide.is_some_and(|g| g.shows(camera, pad))));
            }
            for (field, pad) in super::viewing::GHOST_GUIDES {
                let _ = cx.set_member(&o, field, Value::Bool(guide.is_some_and(|g| g.shows_ghost(pad))));
            }
            let across = guide.map_or(0.0, |g| g.end());
            let _ = cx.set_member(&o, "ghostAcross", Value::Number(across));
            for (field, pad) in super::viewing::LIST_GUIDES {
                let _ = cx.set_member(&o, field, Value::Bool(guide.is_some_and(|g| g.list && g.pad == pad)));
            }
            let pause = guide.map_or_else(String::new, |g| loc.text(g.pause_label()));
            let _ = cx.set_member(&o, "hintPause", Value::str(&pause));
            Some(o)
        }
        DP_QUICK => {
            let o = Value::Object(cx.new_object());
            let mode = fe.ava.session.quick.mode.as_ref();
            let channels = &fe.ava.session.chat.channels;
            let switch = channels.several() && mode.is_none();
            let (title, note) = match (mode, channels.current().filter(|_| switch)) {
                (Some(mode), _) => {
                    let (title, note, _) = people::made(fe, loc, mode);
                    (title, note)
                }
                (None, Some(to)) => {
                    let partner = fe.ava.social.partner.as_ref().map(|p| p.name.clone()).unwrap_or_default();
                    let name = to_name(loc, to.channel, &partner);
                    (format!("[{name}] {}", loc.text("TXT_AVA_QUICK_TITLE")), String::new())
                }
                (None, None) => (loc.text("TXT_AVA_QUICK_TITLE"), String::new()),
            };
            let _ = cx.set_member(&o, "title", Value::str(&title));
            let _ = cx.set_member(&o, "note", Value::str(&note));
            let _ = cx.set_member(&o, "bSwitch", Value::Bool(switch));
            Some(o)
        }
        DP_QUICK_ITEMS => {
            let rows: Vec<(u8, String, bool)> = match &fe.ava.session.quick.mode {
                Some(mode) => {
                    let (_, _, rows) = people::made(fe, loc, mode);
                    (0..u8::MAX).zip(rows).map(|(n, (text, on))| (n, text, on)).collect()
                }
                None => quick_rows(fe, fe.ava.session.quick.shares)
                    .into_iter()
                    .map(|n| {
                        let key = match n {
                            0 => "TXT_AVA_QUICK_TYPE",
                            QUICK_PICK => "TXT_AVA_CHAT_PICK",
                            QUICK_SHARE => "TXT_AVA_CARD_SHARE",
                            _ => QUICK_KEYS.get(usize::from(n) - 1).copied().unwrap_or_default(),
                        };
                        (n, loc.text(key), true)
                    })
                    .collect(),
            };
            let mut items = Vec::new();
            for (n, text, on) in rows {
                let item = Value::Object(cx.new_object());
                let _ = cx.set_member(&item, "strItem", Value::str(&text));
                let _ = cx.set_member(&item, "bEnabled", Value::Bool(on));
                let _ = cx.set_member(&item, "eventAdvance", Value::str("A_AvaQuickChat"));
                let _ = cx.set_member(&item, "eventAdvanceParam", Value::Number(f64::from(n)));
                items.push(item);
            }
            Some(Value::Object(cx.new_array(items)))
        }
        DP_QUICK_INDEX => Some(Value::Number(0.0)),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
