use ssx_ridernet_proto::DropKey;
use ssx_ridernet_proto::event_links::{LinkCode, Share, ShareRequest};
use ssx_ridernet_proto::liveevents::EventId;
use ssx_ridernet_proto::online::{self, Pending, Status};

use super::event_entry::front::tell;
use super::event_join::Page;
use crate::avm1::Ctx;
use crate::avm1::value::Value;
#[cfg(feature = "net")]
use crate::game::fe::ava::session::chat;
use crate::game::fe::screens::id;
use crate::game::fe::{FeEnv, FrontEnd};
use crate::game::presence::invite;
use crate::game::ridernet::Link;

pub const PROVIDER: &str = "avashareevent";
pub const DP: &str = "dp_ava_share_event";
const OPEN: &str = "ava_share_event_open";
const CLOSE: &str = "ava_share_event_close";

// PORT(choice): 2 s, as the report to friends waits: moving over the drop screens asks for the last event alone. The
// console had no Discord.
const SETTLE_S: f32 = 2.0;
// PORT(choice): 15 s, the service's rate for shares being one every 2 s with 10 at once. The console had no Discord.
const RETRY_S: f32 = 15.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Party {
    pub event: EventId,
    pub code: LinkCode,
    pub riders: u32,
    pub open: bool,
    pub drop: DropKey,
    pub event_type: i64,
    pub plate: Option<&'static str>,
}

#[derive(Default)]
pub struct Sharing {
    pub up: bool,
    pub posts: bool,
    asked: Option<bool>,
    code: Option<(EventId, LinkCode)>,
    pending: Option<(EventId, Pending<Share>)>,
    pressed: Option<EventId>,
    copy: Option<String>,
    pub presence: bool,
    seen: Option<EventId>,
    held: f32,
    wait: f32,
    pub party: Option<Party>,
}

impl Sharing {
    pub fn take_copy(&mut self) -> Option<String> {
        self.copy.take()
    }
}

// PORT(choice): the drop screen shares the event it shows, whoever made it, on the left bumper, which the disc's screen
// does not use (`globaldrop.gfx` reads RIGHT_BUMPER alone of the two). The console had no links.
fn shareable(fe: &FrontEnd, env: &FeEnv) -> Option<EventId> {
    let here = fe.screen == id::GLOBAL_DROP && fe.event_join.page == Page::None && fe.popups.stack.is_empty();
    let event = fe.friend_events.current.filter(|_| here && env.ridernet.link() == Link::Connected)?;
    env.live_events.0.get(event).is_some_and(|e| env.live_events.1 < e.ends_at).then_some(event)
}

pub fn frame(fe: &mut FrontEnd, env: &mut FeEnv, dt: f32) {
    let event = shareable(fe, env);
    let posts = event.is_some_and(|event| postable(fe, env, event));
    if std::mem::replace(&mut fe.event_share.posts, posts) != posts {
        fe.publish.push(DP.into());
    }
    let want = event.is_some();
    let s = &mut fe.event_share;
    if want == s.up {
        s.asked = None;
    } else if s.asked != Some(want) {
        s.asked = Some(want);
        env.nav_events.push(if want { OPEN } else { CLOSE }.into());
    }
    answered(fe, env);
    let shown = joinable(fe, env, dt);
    let s = &mut fe.event_share;
    let next = s.pressed.or(shown.map(|s| s.event).filter(|_| s.wait <= 0.0 && s.held >= SETTLE_S));
    let known = s.code.map(|(event, _)| event);
    if s.pending.is_none() && next.is_some() && next != known {
        ask(fe, env, next);
    }
    let s = &mut fe.event_share;
    s.party = shown.and_then(|Shown { event, riders, open, drop, event_type, plate }| {
        s.code.filter(|(of, _)| *of == event).map(|(_, code)| Party {
            event,
            code,
            riders,
            open,
            drop,
            event_type,
            plate,
        })
    });
}

#[derive(Clone, Copy)]
struct Shown {
    event: EventId,
    riders: u32,
    open: bool,
    drop: DropKey,
    event_type: i64,
    plate: Option<&'static str>,
}

// PORT(choice): every event of the player's is offered, one for friends only as a private party (Discord then has no
// Join of its own for whoever sees the presence, but invites and Ask to Join), so he can bring his friends (the user's
// decision, 2026-12-28); the service admits its creator's friends alone, whoever was invited. Only while "Show Friends
// My Event" is on, and only with the presence itself on. The console had no Discord.
fn joinable(fe: &mut FrontEnd, env: &FeEnv, dt: f32) -> Option<Shown> {
    let on = fe.event_share.presence && fe.ava.options.kept.show_my_event && env.ridernet.link() == Link::Connected;
    let event = fe.friend_events.current.filter(|_| on).and_then(|event| {
        let e = env.live_events.0.get(event).filter(|e| env.live_events.1 < e.ends_at)?;
        let event_type = fe.career.event(e.drop.key()).map_or(-1, |made| made.event_type);
        let (drop, plate) = (e.track, invite::plate_of(fe, e.track));
        Some(Shown { event, riders: e.players, open: e.open_to_all(), drop, event_type, plate })
    });
    let s = &mut fe.event_share;
    let dt = dt.max(0.0);
    (s.held, s.wait) = (s.held + dt, (s.wait - dt).max(0.0));
    let seen = event.map(|s| s.event);
    if s.seen != seen {
        (s.seen, s.held, s.wait) = (seen, 0.0, 0.0);
    }
    event
}

fn ask(fe: &mut FrontEnd, env: &mut FeEnv, event: Option<EventId>) {
    let Some(event) = event else { return };
    match online::send::<Share>(env.ridernet.online(), &ShareRequest { event }) {
        Ok(pending) => fe.event_share.pending = Some((event, pending)),
        Err(e) => failed(fe, env, event, &e),
    }
}

fn answered(fe: &mut FrontEnd, env: &mut FeEnv) {
    let Some((event, pending)) = fe.event_share.pending.take() else { return };
    match pending.poll(env.ridernet.online()) {
        Status::Pending => fe.event_share.pending = Some((event, pending)),
        Status::Ready(Ok(shared)) => {
            fe.event_share.code = Some((event, shared.code));
            if fe.event_share.pressed.take_if(|p| *p == event).is_some() {
                fe.event_share.copy = Some(shared.code.page());
            }
        }
        Status::Ready(Err(e)) => failed(fe, env, event, &e),
    }
}

fn failed(fe: &mut FrontEnd, env: &mut FeEnv, event: EventId, e: &dyn std::fmt::Display) {
    fe.note(format!("ridernet: no link for event {}: {e}", event.get()));
    fe.event_share.wait = RETRY_S;
    if fe.event_share.pressed.take_if(|p| *p == event).is_some() {
        tell(fe, env.loc.text("TXT_AVA_SHARE_FAILED"));
    }
}

// PORT(choice): the player's own Public event goes into RiderNet's chat from its drop screen too, on the left trigger,
// which the disc's screen does not read (`globaldrop.gfx` names no trigger); what came of it is said as for the link
// beside it. The console had no text chat.
#[cfg(feature = "net")]
fn postable(fe: &FrontEnd, env: &FeEnv, event: EventId) -> bool {
    chat::cards::postable(fe, env, event)
}

#[cfg(not(feature = "net"))]
fn postable(_: &FrontEnd, _: &FeEnv, _: EventId) -> bool {
    false
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx) -> Value {
    let o = Value::Object(cx.new_object());
    let _ = cx.set_member(&o, "bPost", Value::Bool(fe.event_share.posts));
    o
}

pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str) {
    #[cfg(feature = "net")]
    if action == "A_AvaPostEvent" {
        if fe.ava.social.posting.is_none() && shareable(fe, env).is_some_and(|event| postable(fe, env, event)) {
            fe.play_sound(2);
            chat::cards::post_from_screen(fe, env);
        }
        return;
    }
    if action != "A_AvaShareEvent" || fe.event_share.pressed.is_some() {
        return;
    }
    let Some(event) = shareable(fe, env) else { return };
    fe.play_sound(2);
    match fe.event_share.code.filter(|(of, _)| *of == event) {
        Some((_, code)) => fe.event_share.copy = Some(code.page()),
        None => fe.event_share.pressed = Some(event),
    }
}

pub fn copied(fe: &mut FrontEnd, env: &mut FeEnv, link: &str, ok: bool) {
    let key = if ok { "TXT_AVA_SHARE_COPIED" } else { "TXT_AVA_SHARE_NOT_COPIED" };
    let body = format!("{}\n{link}", env.loc.text(key));
    tell(fe, body);
}

#[cfg(test)]
mod tests;
