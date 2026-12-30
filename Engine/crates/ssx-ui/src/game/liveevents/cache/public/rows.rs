use ssx_ridernet_proto::liveevents::EventId;
use ssx_ridernet_proto::public_events::PublicPageAnswer;

use super::super::Entry;

// PORT(choice): 16 rows, five windows of the list's 3: a held stick (about 8 rows a second) walks them in 2 s, longer
// than a page takes. The console had no paged list.
pub const AHEAD: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    Top,
    Event(EventId),
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    event: EventId,
    name: String,
    ends_at: u32,
    gap: bool,
}

impl Row {
    pub fn of(e: &Entry) -> Self {
        Row { event: e.event, name: e.name.clone(), ends_at: e.ends_at, gap: true }
    }
}

#[derive(Debug, Default)]
pub struct Rows {
    pub drop: u32,
    rows: Vec<Row>,
    top: bool,
    focus: Focus,
    moved: bool,
}

impl Rows {
    pub fn new(drop: u32, mut rows: Vec<Row>) -> Self {
        rows.sort_by_key(|r| std::cmp::Reverse(r.event));
        rows.dedup_by_key(|r| r.event);
        Rows { drop, rows, top: true, focus: Focus::Top, moved: true }
    }

    pub fn reopen(&mut self) {
        (self.top, self.focus, self.moved) = (true, Focus::Top, true);
    }

    pub fn focus(&mut self, focus: Focus) {
        self.moved |= focus != self.focus;
        self.focus = focus;
    }

    pub fn shown(&self) -> impl Iterator<Item = (EventId, String)> {
        self.rows.iter().map(|r| (r.event, r.name.clone()))
    }

    fn at(&self, event: EventId) -> usize {
        self.rows.partition_point(|r| r.event > event)
    }

    fn focused(&self) -> usize {
        match self.focus {
            Focus::Top => 0,
            Focus::Event(event) => self.at(event),
            Focus::End => self.rows.len(),
        }
    }

    pub fn away(&self, event: EventId) -> usize {
        self.at(event).abs_diff(self.focused())
    }

    pub fn wants(&self) -> Option<Option<EventId>> {
        if self.focus == Focus::End && !self.moved {
            return None;
        }
        let at = self.focused();
        let near = at.saturating_sub(AHEAD)..at.saturating_add(AHEAD).min(self.rows.len());
        let rows =
            near.clone().zip(&self.rows[near]).filter(|(_, r)| r.gap).map(|(i, r)| (i.abs_diff(at), Some(r.event)));
        let top = (self.top && at < AHEAD).then_some((at, None));
        top.into_iter().chain(rows).min_by_key(|(away, _)| *away).map(|(_, before)| before)
    }

    fn gap(&mut self, i: usize, due: bool) {
        match i.checked_sub(1).and_then(|i| self.rows.get_mut(i)) {
            Some(row) => row.gap = due,
            None => self.top = due,
        }
    }

    pub fn put(&mut self, before: Option<EventId>, page: &PublicPageAnswer) -> Vec<EventId> {
        let start = before.map_or(0, |b| self.rows.partition_point(|r| r.event >= b));
        let last = page.events.last().map(|d| d.event).filter(|_| page.more);
        let end = last.map_or(self.rows.len(), |last| self.rows.partition_point(|r| r.event >= last)).max(start);
        let below = self.rows[start..end].last().filter(|r| Some(r.event) == last).map(|r| r.gap);
        let rows = page.events.iter().map(|d| Row {
            event: d.event,
            name: d.name.clone(),
            ends_at: d.ends_at,
            gap: Some(d.event) == last && below.unwrap_or(true),
        });
        let old: Vec<Row> = self.rows.splice(start..end, rows.collect::<Vec<_>>()).collect();
        self.gap(start, false);
        self.moved = false;
        old.into_iter().map(|r| r.event).filter(|e| page.events.iter().all(|d| d.event != *e)).collect()
    }

    pub fn miss(&mut self, event: EventId) {
        let i = self.at(event);
        if self.rows.get(i).is_some_and(|r| r.event == event) {
            self.gap(i, true);
        }
    }

    pub fn renew(&mut self) {
        (self.top, self.moved) = (true, true);
        self.rows.iter_mut().for_each(|r| r.gap = true);
    }

    pub fn remove(&mut self, event: EventId) -> bool {
        let i = self.at(event);
        if self.rows.get(i).is_none_or(|r| r.event != event) {
            return false;
        }
        if self.rows.remove(i).gap {
            self.gap(i, true);
        }
        true
    }

    pub fn end(&mut self, now: u32) -> bool {
        let over: Vec<EventId> = self.rows.iter().filter(|r| now >= r.ends_at).map(|r| r.event).collect();
        for event in &over {
            self.remove(*event);
        }
        !over.is_empty()
    }
}

#[cfg(test)]
mod tests;
