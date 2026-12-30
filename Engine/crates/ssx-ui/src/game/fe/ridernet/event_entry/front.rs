use ssx_ridernet_proto::AccountName;
use ssx_ridernet_proto::error::LiveEventsError;
use ssx_ridernet_proto::event_links::{LinkCode, Open, OpenRequest, Opened};
use ssx_ridernet_proto::liveevents::{EventData, EventId};
use ssx_ridernet_proto::online::{self, OnlineError, Pending, Status};

use super::{Entry, Place, Refused, SERVICE_WAIT_S, Service, Step, Wanted};
use crate::game::GameUi;
use crate::game::fe::ava::bounded;
use crate::game::fe::frame_state::FrameState;
use crate::game::fe::loadout::equipment;
use crate::game::fe::pause::{self, LOADING_IN_LOADING_SCREEN, PAUSE_MENU_DISABLE, POPUP_IS_ACTIVE};
use crate::game::fe::popup::POPUP_BODY;
use crate::game::fe::ridernet::event_join::{self, Page, Refusal};
use crate::game::fe::screens::id;
use crate::game::fe::{FeEnv, FrontEnd};
use crate::game::ridernet::Link;

pub const CONFIRM: &str = "ava_join_confirm";
pub const MESSAGE: &str = "ava_join_message";
const LIVE_EVENT_RESULTS: u32 = 0x22;

#[derive(Clone, Debug)]
struct Dialog {
    popup: &'static str,
    body: String,
    raised: bool,
    seen: bool,
}

#[derive(Clone, Copy, Debug)]
struct Going {
    event: EventId,
    waited: f32,
    saving: bool,
}

#[derive(Default)]
pub struct EventEntry {
    entry: Entry,
    pub place: Option<Result<Place, &'static str>>,
    waits: Option<&'static str>,
    opening: Option<Pending<Open>>,
    record: Option<EventData>,
    creator: Option<AccountName>,
    going: Option<Going>,
    dialog: Option<Dialog>,
}

impl EventEntry {
    pub fn idle(&self) -> bool {
        self.entry.idle() && self.going.is_none() && self.dialog.is_none()
    }

    #[cfg(all(test, feature = "net"))]
    pub(crate) fn wanted_event(&self) -> Option<ssx_ridernet_proto::liveevents::EventId> {
        self.record.as_ref().map(|r| r.event)
    }
}

pub fn want(fe: &mut FrontEnd, wanted: Wanted) -> bool {
    let taken = fe.event_entry.going.is_none() && fe.event_entry.entry.want(wanted.clone());
    fe.note(format!("event entry: {wanted:?}{}", if taken { "" } else { ": not now, one is under way" }));
    if taken {
        fe.event_entry.opening = None;
        fe.event_entry.record = None;
        fe.event_entry.creator = None;
    }
    taken
}

pub fn want_record(fe: &mut FrontEnd, record: EventData) -> bool {
    let taken = want(fe, Wanted::Event(record.event));
    if taken {
        fe.event_entry.record = Some(record);
    }
    taken
}

pub fn place(ui: &GameUi) -> Result<Place, &'static str> {
    let Some(fe) = ui.fe.as_ref().filter(|fe| fe.ava.hub.on) else { return Err("the port's menus are off") };
    waits(&[
        (fe.movie_queued(), "a movie"),
        (!fe.popups.stack.is_empty(), "a popup"),
        (fe.savemgr.busy(), "a save"),
        (fe.input_lock > 0, "the input is locked"),
        (ui.nav.busy(), "a change of screens"),
        (ui.views_loading(), "a view loads"),
        (fe.ava.keyboard.active, "the keyboard"),
        (fe.chat_holds_start(), "the chat"),
    ])?;
    if fe.in_drop {
        return level_place(ui, fe);
    }
    let page = ui.nav.is_active("ActivityFeedClosed") || fe.event_join.page != Page::None;
    let gear = {
        use equipment::state::{GEAR, READY, READY_CATEGORY, RIDER};
        !matches!(fe.screen, id::EQUIPMENT | id::EQUIPMENT_INVENTORY)
            || matches!(fe.equipment.state, RIDER | GEAR | READY | READY_CATEGORY)
    };
    #[cfg(feature = "net")]
    let naming = ui.name_prompt_waiting();
    #[cfg(not(feature = "net"))]
    let naming = false;
    #[cfg(feature = "net")]
    let server = !matches!(fe.ava.browser.flow, crate::game::fe::ava::browser::connect::Flow::Idle);
    #[cfg(not(feature = "net"))]
    let server = false;
    waits(&[
        (fe.frame_state != FrameState::FrontEnd || !ui.menus_settled(), "the menus come up"),
        (!page, "a settings page"),
        (matches!(fe.screen, id::BOOT | id::WELCOME_HUB | id::FE_RECONNECT), "the start or the welcome screen"),
        (!gear, "a launch"),
        (ui.nav.is_active("CustomGlobalEventFlow"), "the create screen"),
        (naming, "the name prompt"),
        (server, "a server's join"),
    ])?;
    Ok(Place::Menu)
}

fn level_place(ui: &GameUi, fe: &FrontEnd) -> Result<Place, &'static str> {
    let shut = ui.values.bool(LOADING_IN_LOADING_SCREEN) || ui.values.bool(PAUSE_MENU_DISABLE);
    let hud = fe.screen == id::HUD;
    waits(&[
        (fe.frame_state != FrameState::Level || fe.be_loading, "the level loads"),
        (fe.pause.leaving, "the level is being left"),
        (hud && shut, "the pause menu is shut"),
        (hud && fe.game_pause.paused, "a pause without a menu"),
        (fe.screen == id::PAUSE && (!fe.pause.active || fe.current_drop == pause::FIRST_TUTORIAL), "no Quit"),
        (matches!(fe.screen, LIVE_EVENT_RESULTS | id::EXPLORE_POST_MENU) && fe.network_session, "a server's results"),
        (
            !matches!(fe.screen, id::HUD | id::PAUSE | LIVE_EVENT_RESULTS | id::EXPLORE_POST_MENU),
            "a screen of the level without a way out",
        ),
    ])?;
    Ok(if fe.network_session { Place::Server } else { Place::Run })
}

fn waits(why: &[(bool, &'static str)]) -> Result<(), &'static str> {
    why.iter().find(|(holds, _)| *holds).map_or(Ok(()), |(_, what)| Err(what))
}

pub fn frame(fe: &mut FrontEnd, env: &mut FeEnv, dt: f32) {
    opened(fe, env);
    let place = match fe.event_entry.place {
        Some(Ok(place)) => {
            fe.event_entry.waits = None;
            place
        }
        Some(Err(what)) => {
            if !fe.event_entry.idle() && fe.event_entry.waits.replace(what) != Some(what) {
                fe.note(format!("event entry: waits: {what}"));
            }
            Place::Busy
        }
        None => Place::Busy,
    };
    if fe.event_entry.dialog.is_some() {
        dialog(fe, env, place);
    } else if fe.event_entry.going.is_some() {
        going(fe, env, place, dt);
    } else {
        let service = match env.ridernet.link() {
            Link::Connected => Service::Connected,
            Link::Connecting => Service::Connecting,
            Link::SignedOut | Link::Unreachable => Service::Off,
        };
        if let Some(step) = fe.event_entry.entry.update(dt, place, service) {
            act(fe, env, step);
        }
    }
}

fn act(fe: &mut FrontEnd, env: &mut FeEnv, step: Step) {
    fe.note(format!("event entry: {step:?}"));
    match step {
        Step::Open(code) => open(fe, env, code),
        Step::Ask(place, event) => ask(fe, env, place, event),
        Step::Leave(_) => leave(fe, env),
        Step::Go(event) => {
            let known = env.live_events.0.get(event).is_some_and(|e| e.drop.valid());
            let record = fe.event_entry.record.take().filter(|r| r.event == event && !known);
            env.live_events.0.open(record);
            fe.event_entry.going = Some(Going { event, waited: 0.0, saving: false });
        }
        Step::Say(why) => {
            let body = match fe.event_entry.creator.take() {
                Some(creator) => {
                    let name = bounded(creator.as_str(), AccountName::MAX_BYTES, fe.ava.glyphs.as_ref());
                    env.loc.format(why.text(), &[&name])
                }
                None => env.loc.text(why.text()),
            };
            say(fe, body)
        }
    }
}

fn say(fe: &mut FrontEnd, body: String) {
    fe.event_entry.dialog = Some(Dialog { popup: MESSAGE, body, raised: false, seen: false });
}

pub(in crate::game::fe) fn tell(fe: &mut FrontEnd, body: String) {
    if fe.event_entry.dialog.is_none() {
        say(fe, body);
    }
}

fn open(fe: &mut FrontEnd, env: &mut FeEnv, code: LinkCode) {
    match online::send::<Open>(env.ridernet.online(), &OpenRequest { code }) {
        Ok(pending) => fe.event_entry.opening = Some(pending),
        Err(e) => {
            fe.note(format!("event entry: the link's request: {e}"));
            answer(fe, env, Err(Refused::Failed));
        }
    }
}

fn opened(fe: &mut FrontEnd, env: &mut FeEnv) {
    let Some(pending) = fe.event_entry.opening.take() else { return };
    match pending.poll(env.ridernet.online()) {
        Status::Pending => fe.event_entry.opening = Some(pending),
        Status::Ready(Ok(Opened::Event(record))) => {
            let event = record.event;
            fe.event_entry.record = Some(record);
            answer(fe, env, Ok(event));
        }
        Status::Ready(Ok(Opened::FriendsOf(of))) => {
            fe.event_entry.creator = Some(of.creator);
            answer(fe, env, Err(Refused::Friends(of.network)));
        }
        Status::Ready(Err(e)) => {
            fe.note(format!("event entry: the link was not opened: {e}"));
            answer(fe, env, Err(refused(&e)));
        }
    }
}

fn refused(e: &OnlineError) -> Refused {
    match e {
        OnlineError::Refused(a) if a.code == LiveEventsError::InvalidEventId.into() => Refused::Over,
        OnlineError::Offline => Refused::Offline,
        _ => Refused::Failed,
    }
}

fn answer(fe: &mut FrontEnd, env: &mut FeEnv, answer: Result<EventId, Refused>) {
    if let Some(step) = fe.event_entry.entry.opened(answer) {
        act(fe, env, step);
    }
}

fn ask(fe: &mut FrontEnd, env: &mut FeEnv, place: Place, event: EventId) {
    let known = env.live_events.0.get(event).map(|e| (e.track, e.ends_at));
    let record = fe.event_entry.record.as_ref().filter(|r| r.event == event).map(|r| (r.track, r.ends_at));
    let menu = env.values.bool(event_join::FLOW_GLOBAL_EVENTS_MENU_ENABLED);
    let track = event_join::check_time(menu, record.or(known), env.live_events.1)
        .and_then(|track| fe.career.event(track.0).map(|_| track).ok_or(Refusal::Package(track)));
    let drop = match track {
        Ok(track) => event_join::title_of(fe, env.loc, track),
        Err(why) => {
            fe.event_entry.entry.cancel();
            return say(fe, why.text(env.loc));
        }
    };
    #[cfg(feature = "net")]
    let server = bounded(&fe.ava.session.server, ssx_net_proto::name::MAX_SERVER_NAME_CHARS, fe.ava.glyphs.as_ref());
    #[cfg(not(feature = "net"))]
    let server = String::new();
    let body = match place {
        Place::Server => env.loc.format("TXT_AVA_JOIN_LEAVE_SERVER", &[&server, &drop]),
        _ => env.loc.format("TXT_AVA_JOIN_LEAVE_RUN", &[&drop]),
    };
    fe.event_entry.dialog = Some(Dialog { popup: CONFIRM, body, raised: false, seen: false });
}

// PORT(choice): over a ride the popup comes up on the pause menu, which the entry opens as START does (0x82380C30), so
// a single-player ride stands still while it is read and "No" leaves the player in that menu, his to resume from; a
// dedicated server's ride goes on under it as under every screen of a session's pause menu. The console joined events
// only from its menus and had no such question.
fn dialog(fe: &mut FrontEnd, env: &mut FeEnv, place: Place) {
    let Some(d) = fe.event_entry.dialog.as_mut() else { return };
    if d.raised {
        if fe.popups.stack.iter().any(|name| name == d.popup) {
            d.seen = true;
        } else if d.seen && place != Place::Busy {
            closed(fe, env, false);
        }
        return;
    }
    if d.popup == CONFIRM && place == Place::Menu {
        fe.event_entry.dialog = None;
        return;
    }
    match place {
        Place::Busy => {}
        Place::Run | Place::Server if fe.screen == id::HUD => {
            pause::pause_menu(fe, env);
        }
        Place::Menu | Place::Run | Place::Server => {
            d.raised = true;
            env.values.set_bool(POPUP_IS_ACTIVE, true);
            env.values.set_str(POPUP_BODY, d.body.clone());
            env.nav_events.push(d.popup.into());
        }
    }
}

pub fn nav_action(fe: &mut FrontEnd, env: &mut FeEnv, name: &str) {
    closed(fe, env, name == "do_ava_join_yes");
}

fn closed(fe: &mut FrontEnd, env: &mut FeEnv, yes: bool) {
    let Some(d) = fe.event_entry.dialog.take() else { return };
    env.values.set_bool(POPUP_IS_ACTIVE, false);
    if d.popup == CONFIRM
        && let Some(step) = fe.event_entry.entry.answered(yes)
    {
        act(fe, env, step);
    }
}

fn leave(fe: &mut FrontEnd, env: &mut FeEnv) {
    match fe.screen {
        LIVE_EVENT_RESULTS => crate::game::liveevents::results_screen::action(fe, env, "A_GameQuitStage"),
        id::EXPLORE_POST_MENU => crate::game::fe::menus::postrace::action(fe, env, "A_GameQuitStage"),
        _ => {
            pause::nav_action(fe, env, "do_event_quit");
        }
    }
}

fn going(fe: &mut FrontEnd, env: &mut FeEnv, place: Place, dt: f32) {
    let Some(mut g) = fe.event_entry.going else { return };
    if g.saving {
        if fe.event_join.event.is_none() {
            fe.event_entry.going = None;
        }
        return;
    }
    // PORT(choice): up to 20 s for the events list to take a link's event, which it does with its next tick once the
    // session's first public query was answered, and for the globe to have the event's drop: the tick posts the list's
    // changes, after a level a second later, and a drop screen asked for before that has no mountain. The console's
    // list learned events from its own queries alone and its globe opened only the drops it already showed.
    g.waited += dt.max(0.0);
    fe.event_entry.going = Some(g);
    if env.live_events.0.opening() || env.live_events.0.unposted() {
        if g.waited >= SERVICE_WAIT_S {
            env.live_events.0.open(None);
            fe.event_entry.going = None;
            say(fe, env.loc.text(Refused::Failed.text()));
        }
        return;
    }
    if place != Place::Menu || fe.event_join.event.is_some() {
        return;
    }
    match event_join::go(fe, env, g.event) {
        Ok(()) => fe.event_entry.going = Some(Going { saving: true, ..g }),
        Err(why) => {
            fe.event_entry.going = None;
            say(fe, why.text(env.loc));
        }
    }
}

pub fn gone(fe: &mut FrontEnd, env: &mut FeEnv, why: Refusal) {
    if fe.event_entry.going.take_if(|g| g.saving).is_some() {
        say(fe, why.text(env.loc));
    }
}

#[cfg(test)]
mod tests;
