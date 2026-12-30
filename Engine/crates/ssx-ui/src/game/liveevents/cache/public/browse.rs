use ssx_ridernet_proto::DropKey;
use ssx_ridernet_proto::liveevents::EventId;
use ssx_ridernet_proto::online::{self, OnlineError, Pending, Status};
use ssx_ridernet_proto::public_events::{PublicPage, PublicPageAnswer, PublicPageRequest};

use super::{EventCache, Frame, Message, RETRY_MOST_S, RETRY_S};

// PORT(choice): as many as the page lists (256), so eight full pages of 32: every one while no more run; else the newest
// of the drops with the most riders, whose events a player most likely wants. Every other running event is in its drop's list on the globe. The console listed
// no event of a stranger.
pub const MOST: usize = 256;
// PORT(choice): 0.25 s, the service's own rate for them (4 a second and account), so 70 drops with a few events each
// are read in 18 s, the busiest ones first. The console had no such read.
const PACE_S: f32 = 0.25;

#[derive(Debug, Default)]
pub(super) struct Browse {
    pub(super) open: bool,
    pub(super) due: bool,
    left: Vec<(u32, Option<EventId>)>,
    page: Option<(Pending<PublicPage>, PublicPageRequest)>,
    read: usize,
    wait: f32,
    failed: u32,
}

impl EventCache {
    pub fn browse_public(&mut self, open: bool) {
        let old = std::mem::replace(&mut self.public.browse, Browse { open, due: open, ..Browse::default() });
        self.no_completion.0.extend(old.page.map(|(pending, _)| pending.id()));
    }

    pub(super) fn tick_browse(&mut self, f: &mut Frame<'_>) {
        self.read_browsed(f);
        let p = &mut self.public;
        let b = &mut p.browse;
        b.wait = (b.wait - f.dt).max(0.0);
        if !b.open || !self.answered || b.page.is_some() {
            return;
        }
        if std::mem::take(&mut b.due) {
            let mut drops: Vec<_> = p.totals.values().map(|d| (d.players, d.events, d.track.0)).collect();
            drops.sort_unstable();
            b.left = drops.into_iter().map(|(.., track)| (track, None)).collect();
            b.read = 0;
        }
        if b.wait > 0.0 || b.read >= MOST {
            return;
        }
        let Some(&(track, before)) = b.left.last() else { return };
        let request = PublicPageRequest { track: DropKey(track), before };
        match online::send::<PublicPage>(f.online, &request) {
            Ok(pending) => {
                b.page = Some((pending, request));
                b.wait = PACE_S;
            }
            Err(e) => self.browse_failed(&e.to_string()),
        }
    }

    fn read_browsed(&mut self, f: &mut Frame<'_>) {
        let Some((pending, _)) = &self.public.browse.page else { return };
        let Status::Ready(end) = pending.poll(f.online) else { return };
        let Some((_, asked)) = self.public.browse.page.take() else { return };
        if !self.answered {
            return;
        }
        let end = end.and_then(|page| match page.answers(&asked) {
            Ok(()) => Ok(page),
            Err(e) => Err(OnlineError::InvalidAnswer(format!("publicCustomEvents: {e}"))),
        });
        match end {
            Ok(page) => self.take_browsed(f, asked, &page),
            Err(e) => self.browse_failed(&e.to_string()),
        }
    }

    fn take_browsed(&mut self, f: &mut Frame<'_>, asked: PublicPageRequest, page: &PublicPageAnswer) {
        let b = &mut self.public.browse;
        b.failed = 0;
        b.read += page.events.len();
        b.left.retain(|&page| page != (asked.track.0, asked.before));
        if let Some(last) = page.events.last().filter(|_| page.more) {
            b.left.insert(0, (asked.track.0, Some(last.event)));
        }
        if self.public.list.drop == asked.track.0 {
            self.take_page(f, asked, page);
            return;
        }
        let posted = f.messages.len();
        for d in &page.events {
            self.take_public(f, d, true);
        }
        let filled = f.messages.split_off(posted.min(f.messages.len()));
        f.messages.extend(filled.into_iter().filter(|m| !matches!(m, Message::EntryFilled { .. })));
    }

    fn browse_failed(&mut self, why: &str) {
        self.notes.push(format!("liveevents: no public custom events for the Events page: {why}"));
        let b = &mut self.public.browse;
        b.wait = (RETRY_S * 2f32.powi(b.failed.min(16) as i32)).min(RETRY_MOST_S);
        b.failed = b.failed.saturating_add(1);
    }
}
