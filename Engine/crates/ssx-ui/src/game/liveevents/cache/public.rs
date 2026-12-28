use std::collections::BTreeMap;

use ssx_ridernet_proto::liveevents::{EventData, EventId, Network};
use ssx_ridernet_proto::notifications::EventInfo;
use ssx_ridernet_proto::online::{self, OnlineError, Pending, Status};
use ssx_ridernet_proto::public_events::{
    DropTotals, PAGE_EVENTS, PublicPage, PublicPageAnswer, PublicPageRequest, PublicTotals, PublicTotalsAnswer,
};
use ssx_ridernet_proto::{DropKey, Empty};

use super::{Entry, EventCache, Frame, MAX_ENTRIES, fill};
use crate::game::liveevents::Message;

mod browse;
mod rows;
pub use browse::MOST as MOST_BROWSED;
pub use rows::Focus;
use rows::Rows;

// PORT(choice): 60 s, and at once on a new connection: the panels' counts of events, riders and pots, one small answer
// for all drops; the events a player looks at bring their own by their subscriptions. The console asked for its public
// events every 30 s while a drop had none (+0x9C3E0) and for custom events never.
pub const TOTALS_PERIOD_S: f32 = 60.0;
// PORT(choice): 2 s, at most 60 s: the list stays usable with the rows it has and goes on by itself. The console had no
// paged list.
pub const RETRY_S: f32 = 2.0;
pub const RETRY_MOST_S: f32 = 60.0;
// PORT(choice): a page and the rows loaded ahead (32 + 16), so what the player reaches next is there. The console had
// no such event and never dropped one before its end.
const KEPT_AROUND: usize = PAGE_EVENTS + rows::AHEAD;
// PORT(choice): 1, a friend of the creator's: SPRT counts the friendships between the creator and the player along the
// joined posts (0 the creator's own, each reader one more: 0x82416E40), and a player who found the event in the public
// list has no such chain (the entry's -1, which a friend's game would count on to 0, the creator's). With 1 the fill's
// own check SPRT <= DEGS + 1 passes here, and the player's joined post (its SPRT) reaches friends and their friends
// also in a game that reads the event as Everyone. The console's posts carried the chain's length alone.
pub const SPRT: u32 = 1;

#[derive(Debug, Default)]
pub(super) struct Public {
    pub(super) list: Rows,
    open: bool,
    page: Option<(Pending<PublicPage>, PublicPageRequest)>,
    wait: f32,
    failed: u32,
    changed: bool,
    seen: Vec<u32>,
    leaving: Vec<Entry>,
    totals: BTreeMap<u32, DropTotals>,
    timer: f32,
    request: Option<Pending<PublicTotals>>,
    browse: browse::Browse,
}

impl Entry {
    pub fn passing(&self) -> bool {
        self.listed && !self.joined && self.friends.is_empty()
    }
}

impl EventCache {
    pub fn open_public(&mut self, drop: u32) {
        let p = &mut self.public;
        p.open = true;
        (p.wait, p.failed) = (0.0, 0);
        p.seen.retain(|&d| d != drop);
        p.seen.push(drop);
        if p.list.drop == drop {
            p.list.reopen();
            return;
        }
        if let Some((pending, _)) = p.page.take() {
            self.no_completion.0.push(pending.id());
        }
        let held = self.entries.iter().filter(|e| e.listed && e.track.0 == drop).map(rows::Row::of);
        p.list = Rows::new(drop, held.collect());
    }

    pub fn close_public(&mut self) {
        self.public.open = false;
    }

    pub fn focus_public(&mut self, focus: Focus) {
        self.public.list.focus(focus);
    }

    // PORT(choice): newest first behind the rows the console's walk gives (0x82405190: the ui_drop class's order, by
    // hashes of the generated names), so a page adds its rows at the end and no row moves; a row stays when its entry
    // gave way (its name kept) and is filled again when the player comes near. The console's rows were its cache's
    // entries alone.
    pub fn public_rows(&self, drop: u32) -> Vec<(EventId, String)> {
        let removed = |event: EventId| self.was_removed(event);
        if self.public.list.drop == drop {
            return self.public.list.shown().filter(|(event, _)| !removed(*event)).collect();
        }
        let mut held: Vec<(EventId, String)> = self
            .entries
            .iter()
            .filter(|e| e.passing() && e.track.0 == drop)
            .map(|e| (e.event, e.name.clone()))
            .collect();
        held.sort_by_key(|(event, _)| std::cmp::Reverse(*event));
        held
    }

    pub fn public_totals(&self) -> &BTreeMap<u32, DropTotals> {
        &self.public.totals
    }

    pub(super) fn tick_public(&mut self, f: &mut Frame<'_>) {
        for e in std::mem::take(&mut self.public.leaving) {
            let (_, mut g) = self.split();
            fill::end_entry(&mut g, &e, f.drops);
            self.dirty = true;
        }
        self.public.changed |= self.public.list.end(f.now);
        self.read_page(f);
        self.ask_page(f);
        self.sum(f);
        self.tick_browse(f);
        if std::mem::take(&mut self.public.changed) {
            f.messages.push(Message::PublicRows { track: DropKey(self.public.list.drop) });
        }
    }

    fn read_page(&mut self, f: &mut Frame<'_>) {
        let Some((pending, _)) = &self.public.page else { return };
        let Status::Ready(end) = pending.poll(f.online) else { return };
        let Some((_, asked)) = self.public.page.take() else { return };
        if !self.answered {
            return;
        }
        let end = end.and_then(|page| match page.answers(&asked) {
            Ok(()) => Ok(page),
            Err(e) => Err(OnlineError::InvalidAnswer(format!("publicCustomEvents: {e}"))),
        });
        match end {
            Ok(page) => self.take_page(f, asked, &page),
            Err(e) => {
                self.notes.push(format!("liveevents: no page of public custom events: {e}"));
                self.later();
            }
        }
    }

    fn later(&mut self) {
        let p = &mut self.public;
        p.wait = (RETRY_S * 2f32.powi(p.failed.min(16) as i32)).min(RETRY_MOST_S);
        p.failed = p.failed.saturating_add(1);
    }

    fn take_page(&mut self, f: &mut Frame<'_>, asked: PublicPageRequest, page: &PublicPageAnswer) {
        self.public.changed = true;
        let missing = self.public.list.put(asked.before, page);
        self.to_check.extend(missing);
        let posted = f.messages.len();
        let mut full = false;
        for d in &page.events {
            if !self.take_public(f, d, true) {
                self.public.list.miss(d.event);
                full = true;
            }
        }
        let filled = f.messages.split_off(posted.min(f.messages.len()));
        f.messages.extend(filled.into_iter().filter(|m| !matches!(m, Message::EntryFilled { .. })));
        if full {
            self.later();
        } else {
            self.public.failed = 0;
        }
    }

    fn ask_page(&mut self, f: &mut Frame<'_>) {
        self.public.wait = (self.public.wait - f.dt).max(0.0);
        let p = &self.public;
        if !p.open || !self.answered || p.page.is_some() || p.wait > 0.0 {
            return;
        }
        let Some(before) = p.list.wants() else { return };
        let request = PublicPageRequest { track: DropKey(p.list.drop), before };
        match online::send::<PublicPage>(f.online, &request) {
            Ok(pending) => self.public.page = Some((pending, request)),
            Err(e) => {
                self.notes.push(format!("liveevents: the public custom events not asked: {e}"));
                self.later();
            }
        }
    }

    fn sum(&mut self, f: &mut Frame<'_>) {
        if let Some(pending) = &self.public.request
            && let Status::Ready(end) = pending.poll(f.online)
        {
            self.public.request = None;
            match end {
                Ok(answer) if self.answered => self.take_totals(f, answer),
                Ok(_) => {}
                Err(e) => self.notes.push(format!("liveevents: no sums of the public custom events: {e}")),
            }
        }
        self.public.timer -= f.dt;
        if self.public.timer >= 0.0 || self.public.request.is_some() || !self.answered {
            return;
        }
        self.public.timer = TOTALS_PERIOD_S;
        match online::send::<PublicTotals>(f.online, &Empty {}) {
            Ok(pending) => self.public.request = Some(pending),
            Err(e) => self.notes.push(format!("liveevents: the public custom events' sums not asked: {e}")),
        }
    }

    fn take_totals(&mut self, f: &mut Frame<'_>, answer: PublicTotalsAnswer) {
        let new: BTreeMap<u32, DropTotals> = answer.drops.into_iter().map(|d| (d.track.0, d)).collect();
        let old = std::mem::replace(&mut self.public.totals, new);
        if old == self.public.totals {
            return;
        }
        self.dirty = true;
        self.public.browse.due = true;
        let shown = self.shown;
        if old.get(&shown) != self.public.totals.get(&shown) && shown != self.public.list.drop {
            f.messages.push(Message::PublicRows { track: DropKey(shown) });
        }
        self.public.changed |= shown == self.public.list.drop;
    }

    pub(super) fn take_public(&mut self, f: &mut Frame<'_>, d: &EventData, listed: bool) -> bool {
        if self.was_removed(d.event) {
            return true;
        }
        let i = match self.entries.iter().position(|e| e.event == d.event) {
            Some(i) => i,
            None => {
                if !self.room(d.event) {
                    return false;
                }
                let mut e = Entry::new(d.event);
                e.public = false;
                e.listed = listed;
                self.entries.push(e);
                self.dirty = true;
                self.entries.len() - 1
            }
        };
        let Some(e) = self.entries.get(i) else { return false };
        if e.drop.valid() {
            if (e.pool, e.players, e.h2h_members) != (d.pool, d.players, d.h2h_members.unwrap_or(0)) {
                let info = EventInfo { event: d.event, pool: d.pool, players: d.players, h2h_members: d.h2h_members };
                self.info_updated(info, f.messages);
            }
            return true;
        }
        let (entries, mut g) = self.split();
        if let Some(e) = entries.get_mut(i) {
            fill::fill(&mut g, e, f, d);
        }
        true
    }

    // PORT(choice): the cache keeps the port's 1 024 places, the strangers' events have no number of their own, and any
    // event that needs a place takes a stranger's: first of the drops whose list is not the last opened, the drop opened
    // longest ago first and of one drop its oldest event first; then of the last opened list the row farthest from the
    // highlighted one, never within 48 rows of it. Never the event shown, followed, ridden or entered, or one a friend
    // competes in. A row keeps its place in the list and is loaded again when the player comes near. The console kept
    // every event to its end.
    pub(super) fn give_way(&mut self) -> bool {
        let p = &self.public;
        let held = |e: &Entry| {
            Some(e.event) == self.current
                || self.active.contains(&e.event)
                || self.joined.contains(&e.event)
                || (e.drop.valid() && e.drop.key() == self.shown)
        };
        let order = |e: &Entry| {
            if e.track.0 == p.list.drop {
                let away = p.list.away(e.event);
                (away > KEPT_AROUND).then_some((1, usize::MAX - away, e.event))
            } else {
                let opened = p.seen.iter().position(|&d| d == e.track.0).map_or(0, |i| i + 1);
                Some((0, opened, e.event))
            }
        };
        let free = self.entries.iter().enumerate().filter(|(_, e)| e.passing() && !held(e));
        let Some((_, i)) = free.filter_map(|(i, e)| order(e).map(|o| (o, i))).min() else { return false };
        let e = self.entries.remove(i);
        if e.track.0 == self.public.list.drop {
            self.public.list.miss(e.event);
        }
        self.public.leaving.push(e);
        true
    }

    pub(super) fn renew_public(&mut self) {
        self.public.timer = 0.0;
        self.public.browse.due = true;
        self.public.list.renew();
        let list = self.public.list.drop;
        let mut kept = Vec::with_capacity(self.entries.len());
        for e in std::mem::take(&mut self.entries) {
            let held = Some(e.event) == self.current || self.active.contains(&e.event) || e.drop.key() == self.shown;
            if e.passing() && e.track.0 != list && !held {
                self.public.leaving.push(e);
            } else {
                kept.push(e);
            }
        }
        self.entries = kept;
    }

    pub(super) fn public_ended(&mut self, event: EventId) {
        self.public.changed |= self.public.list.remove(event);
    }

    pub(super) fn public_made(&mut self) {
        self.public.timer = 0.0;
    }

    pub(super) fn reset_public(&mut self) {
        self.browse_public(self.public.browse.open);
        let p = &mut self.public;
        self.no_completion.0.extend(p.page.take().map(|(pending, _)| pending.id()));
        self.no_completion.0.extend(p.request.take().map(|pending| pending.id()));
        *p = Public {
            list: Rows::new(p.list.drop, Vec::new()),
            open: p.open,
            leaving: std::mem::take(&mut p.leaving),
            changed: p.open,
            browse: std::mem::take(&mut p.browse),
            ..Public::default()
        };
    }
}

const _: () = assert!(MAX_ENTRIES > 4 * KEPT_AROUND, "the rows around the highlighted one always fit");
const _: () = assert!(Network::Public as u8 == 3);

#[cfg(test)]
mod tests;
