// PORT(choice): a spectator's list, after the standings page of the menus to come: the event's three best runs with
// their places and results, and under them the players who ride now. A run is watched only when it is picked here; the
// rider keys go through the players alone. A server's session records no runs, so its list has the players only. The
// retail game has no spectator.

use super::viewing::initials;
use crate::avm1::Ctx;
use crate::avm1::value::Value;
use crate::game::fe::{FeEnv, FrontEnd};
use crate::game::hud::billboards::html_text;
use crate::game::loc::Localization;

pub const DP: &str = "dp_ava_standings";
pub const OPEN: &str = "ava_standings_open";
pub const CLOSE: &str = "ava_standings_close";

pub const RUNS: usize = 3;
/// The view's rows of players; more of them scroll.
pub const ROWS: usize = 7;
/// A row's height in the view: the list stands on the watched rider's card, so fewer rows bring it down.
const ROW_HEIGHT: f64 = 36.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// A recorded run, by its ghost.
    Run(i32),
    Rider(u32),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// None: a row that cannot be watched (a run without a recording).
    pub pick: Option<Pick>,
    pub place: String,
    pub name: String,
    pub rider: String,
    pub result: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Standings {
    /// The best runs, the best first; none where no runs are recorded.
    top: Option<Vec<Entry>>,
    players: Vec<Entry>,
    /// The results' column title.
    label: &'static str,
    watched: Option<Pick>,
    focus: Option<Pick>,
    /// Where the focus was among the rows that can be picked, for one that is gone.
    at: usize,
    first: usize,
}

impl Standings {
    pub fn fill(&mut self, top: Option<Vec<Entry>>, players: Vec<Entry>, label: &'static str, watched: Option<Pick>) {
        (self.top, self.players, self.label, self.watched) = (top, players, label, watched);
        self.focus = self.focus.or(watched);
        self.step(0);
    }

    fn picks(&self) -> Vec<Pick> {
        self.top.iter().flatten().take(RUNS).chain(&self.players).filter_map(|e| e.pick).collect()
    }

    pub fn step(&mut self, by: i32) {
        let picks = self.picks();
        let Some(last) = picks.len().checked_sub(1) else {
            (self.focus, self.at, self.first) = (None, 0, 0);
            return;
        };
        let now = self.focus.and_then(|f| picks.iter().position(|p| *p == f)).unwrap_or(self.at.min(last));
        self.at = now.saturating_add_signed(by as isize).min(last);
        self.focus = Some(picks[self.at]);
        self.first = match self.players.iter().position(|e| e.pick == self.focus) {
            Some(k) => self.first.clamp((k + 1).saturating_sub(ROWS), k),
            None => 0,
        }
        .min(self.players.len().saturating_sub(ROWS));
    }

    pub fn focused(&self) -> Option<Pick> {
        self.focus
    }
}

const TEXTS: [&str; 5] = ["Place", "Tile", "Name", "Rider", "Result"];
const FLAGS: [&str; 3] = ["", "On", "At"];
// (the row with the focus is dark on the mock-up's cyan bar)
const FOCUS_COLOR: &str = "#04151C";

/// The list's view: it is up while the spectator has the list open.
#[derive(Default)]
pub struct Shown {
    up: bool,
    active: bool,
    dirty: bool,
    list: Standings,
}

pub fn activate(fe: &mut FrontEnd, on: bool) {
    let v = &mut fe.ava.standings;
    (v.active, v.dirty) = (on, on);
}

pub fn update(fe: &mut FrontEnd, env: &mut FeEnv) {
    let v = &mut fe.ava.standings;
    let list = fe.ava.session.standings.as_ref();
    if list.is_some() != v.up {
        v.up = !v.up;
        env.nav_events.push(if v.up { OPEN } else { CLOSE }.into());
    }
    // (the last rows stay while the view leaves)
    if let Some(list) = list
        && *list != v.list
    {
        (v.list, v.dirty) = (list.clone(), true);
    }
    if v.active && std::mem::take(&mut v.dirty) {
        fe.publish.push(DP.into());
    }
}

fn row(cx: &mut Ctx, o: &Value, prefix: &str, entry: Option<&Entry>, s: &Standings) {
    let pick = entry.and_then(|e| e.pick);
    let on = pick.is_some() && pick == s.focus;
    let texts = entry.map_or_else(Default::default, |e| {
        [e.place.clone(), initials(&e.name), e.name.clone(), e.rider.clone(), e.result.clone()]
    });
    for (field, text) in TEXTS.iter().zip(texts) {
        let text = html_text(&text);
        let text = if on && *field != "Tile" { format!("<font color=\"{FOCUS_COLOR}\">{text}</font>") } else { text };
        let _ = cx.set_member(o, &format!("{prefix}{field}"), Value::str(&text));
    }
    for (field, flag) in FLAGS.iter().zip([entry.is_some(), on, pick.is_some() && pick == s.watched]) {
        let _ = cx.set_member(o, &format!("b{prefix}{field}"), Value::Bool(flag));
    }
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx, loc: &mut Localization) -> Value {
    let s = &fe.ava.standings.list;
    let o = Value::Object(cx.new_object());
    let _ = cx.set_member(&o, "bRuns", Value::Bool(s.top.is_some()));
    let _ = cx.set_member(&o, "bLobby", Value::Bool(s.top.is_none()));
    let count = s.players.len();
    let part = if count > ROWS {
        let last = (s.first + ROWS).min(count);
        loc.format("TXT_AVA_SPECTATE_LIST_PART", &[&(s.first + 1).to_string(), &last.to_string(), &count.to_string()])
    } else if s.top.is_none() {
        loc.text(s.label)
    } else {
        String::new()
    };
    for (field, text) in [
        ("listTitle", loc.text("TXT_AVA_SPECTATE_KEY_LIST")),
        ("listTop", loc.text("TXT_AVA_SPECTATE_LIST_TOP")),
        ("listMeasure", loc.text(s.label)),
        ("listPlayers", loc.text("TXT_AVA_SPECTATE_LIST_PLAYERS")),
        ("listPart", part),
    ] {
        let _ = cx.set_member(&o, field, Value::str(&text));
    }
    let free = ROWS.saturating_sub(count);
    let _ = cx.set_member(&o, "listDown", Value::Number(free as f64 * ROW_HEIGHT));
    for k in 0..RUNS {
        // (a place nobody has yet keeps its row)
        let empty = Entry { place: (k + 1).to_string(), name: "-".into(), ..Entry::default() };
        let entry = s.top.as_ref().map(|t| t.get(k).unwrap_or(&empty));
        row(cx, &o, &format!("run{k}"), entry, s);
    }
    for k in 0..ROWS {
        row(cx, &o, &format!("pl{k}"), s.players.get(s.first + k), s);
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(pick: Option<Pick>) -> Entry {
        Entry { pick, ..Entry::default() }
    }

    fn riders(ids: std::ops::Range<u32>) -> Vec<Entry> {
        ids.map(|k| entry(Some(Pick::Rider(k)))).collect()
    }

    #[test]
    fn the_focus_starts_at_the_watched_rider_and_passes_a_run_without_a_recording() {
        let mut s = Standings::default();
        let top = vec![entry(Some(Pick::Run(5))), entry(None), entry(Some(Pick::Run(7)))];
        s.fill(Some(top), riders(1..3), "", Some(Pick::Rider(1)));
        assert_eq!(s.focused(), Some(Pick::Rider(1)));
        s.step(-1);
        assert_eq!(s.focused(), Some(Pick::Run(7)));
        s.step(-1);
        assert_eq!(s.focused(), Some(Pick::Run(5)));
        s.step(-1);
        assert_eq!(s.focused(), Some(Pick::Run(5)), "the first row holds");
        s.step(9);
        assert_eq!(s.focused(), Some(Pick::Rider(2)), "so does the last");
    }

    #[test]
    fn the_rows_scroll_with_the_focus_and_a_rider_that_left_gives_it_to_the_next() {
        let mut s = Standings::default();
        s.fill(None, riders(0..10), "", None);
        assert_eq!((s.focused(), s.first), (Some(Pick::Rider(0)), 0));
        s.step(8);
        assert_eq!((s.focused(), s.first), (Some(Pick::Rider(8)), 2));
        s.step(-3);
        assert_eq!((s.focused(), s.first), (Some(Pick::Rider(5)), 2));
        let mut left = riders(0..10);
        left.remove(5);
        s.fill(None, left, "", None);
        assert_eq!(s.focused(), Some(Pick::Rider(6)));
        s.fill(None, Vec::new(), "", None);
        assert_eq!((s.focused(), s.first), (None, 0));
    }

    #[test]
    fn the_view_has_every_field_of_the_list() {
        let text = include_str!("../../../../../../../assets/fe/views/ava_standings.json");
        let logic = crate::author::Layout::parse("ava_standings.json", text).expect("the layout").logic;
        let rows = (0..RUNS).map(|k| format!("run{k}")).chain((0..ROWS).map(|k| format!("pl{k}")));
        for prefix in rows {
            for f in TEXTS {
                assert!(logic.texts.iter().any(|t| t.field == format!("{prefix}{f}")), "{prefix}{f}");
            }
            for f in FLAGS {
                assert!(logic.visibles.iter().any(|t| t.field == format!("b{prefix}{f}")), "b{prefix}{f}");
            }
        }
        assert!(logic.drops.iter().any(|d| d.field == "listDown"), "the list stands on the card");
    }
}
