use super::*;
use crate::game::event_riders::glue::here;
use crate::game::fe::ActionParam;
use crate::game::fe::hint::INPUT_LOCK_COUNT;
use crate::game::liveevents::cache::public::Focus;
use crate::game::liveevents::screen::{DropRecords, FeRecords, Selection, custom_events};
use crate::game::liveevents::ui;
use ssx_ridernet_proto::liveevents::{EventId, MAX_EVENTS};

pub const DP_ENABLED: &str = "dp_custom_events_list_enabled";
pub const DP_DATA: &str = "dp_custom_events_list_data";
pub const DP_INDEX: &str = "dp_custom_events_list_index";
pub const HIGHLIGHTED: &str = "A_TrackCustomEventHighlighted";
pub const CREATE_ROW: i32 = -1;
pub const H2H_ROW: i32 = -2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListRow {
    Event(EventId),
    HeadToHead,
    Create,
}

// PORT(choice): when rows before the highlighted one come or go (a page of new events above it, an event that ended),
// the index is published so the highlight stays on its row, and rows that became fewer are published after it. The
// console rebuilt the list the same way with no index: the highlight then stood on another event.
#[derive(Clone, Copy, Debug, Default)]
pub struct ListFocus {
    row: Option<ListRow>,
    at: usize,
    rows: usize,
    moved: bool,
    stale: Option<i32>,
    later: u8,
}

pub fn input_lock(values: &mut UiValues, release: bool) {
    let n = values.int(INPUT_LOCK_COUNT);
    let n = if release { n.saturating_sub(1).max(0) } else { n.saturating_add(1) };
    values.set_int(INPUT_LOCK_COUNT, n);
}

pub fn set_open(fe: &mut FrontEnd, values: &mut UiValues, open: bool) {
    fe.globe.custom_list_open = open;
    input_lock(values, !open);
    if open {
        fe.publish.push(DP_DATA.into());
    }
    fe.publish.push(DP_ENABLED.into());
}

fn publish_index(fe: &mut FrontEnd, index: i32) {
    fe.globe.custom_list_index = index;
    fe.publish.push(DP_INDEX.into());
}

pub fn build(fe: &FrontEnd, cx: &mut Ctx, values: &UiValues, loc: &mut Localization, dp: &str) -> Option<Value> {
    match dp {
        DP_ENABLED => Some(Value::Bool(fe.globe.custom_list_open)),
        DP_INDEX => Some(Value::Number(f64::from(fe.globe.custom_list_index))),
        DP_DATA => {
            let mut rows = Vec::new();
            for (i, name) in values.list(ui::CUSTOM_EVENT_NAMES).iter().enumerate() {
                let o = Value::Object(cx.new_object());
                // PORT(choice): the row of an event with riders at it now says so behind the name ("frosty • 3 here",
                // round rnridejoins1), in the cell's own centred text: the longest name leaves it 251 of its 396 px. A
                // row whose event nobody is at is the console's, whose rows were the names alone.
                let text = match fe.event_riders.at_row(i) {
                    Some(riders) => format!("{name} \u{2022} {}", here(loc, riders)),
                    None => name.clone(),
                };
                let _ = cx.set_member(&o, "strItem", Value::str(&text));
                let _ = cx.set_member(&o, "bEnabled", Value::Bool(true));
                let _ = cx.set_member(&o, "eventHighlight", Value::str(HIGHLIGHTED));
                let _ = cx.set_member(&o, "eventHighlightParam", Value::Number(i as f64));
                rows.push(o);
            }
            let tu302 = fe.executable.runs_head_to_head();
            let mut create_row = |key: &str, param: f64| {
                let o = Value::Object(cx.new_object());
                let text = loc.text(key);
                let _ = cx.set_member(&o, "strItem", Value::str(&text));
                let _ = cx.set_member(&o, "bEnabled", Value::Bool(true));
                let _ = cx.set_member(&o, "bUseBlueTint", Value::Bool(true));
                let _ = cx.set_member(&o, "eventHighlight", Value::str(HIGHLIGHTED));
                let _ = cx.set_member(&o, "eventHighlightParam", Value::Number(param));
                o
            };
            if tu302 && values.int(ui::IS_HEAD_TO_HEAD_ENABLED) != 0 {
                rows.push(create_row("TXT_LIVEEVENT_CREATE_H2H_EVENT", f64::from(H2H_ROW)));
            }
            let key = if tu302 { "TXT_LIVEEVENT_CREATE_GLOBAL_EVENT" } else { "TXT_LIVEEVENT_CREATE_EVENT" };
            rows.push(create_row(key, f64::from(CREATE_ROW)));
            Some(Value::Object(cx.new_array(rows)))
        }
        _ => None,
    }
}

fn has_h2h_row(fe: &FrontEnd, values: &UiValues) -> bool {
    fe.executable.runs_head_to_head() && values.int(ui::IS_HEAD_TO_HEAD_ENABLED) != 0
}

fn param_at(at: usize, events: usize, h2h: bool) -> i32 {
    match at.checked_sub(events) {
        None => i32::try_from(at).unwrap_or(i32::MAX),
        Some(0) if h2h => H2H_ROW,
        Some(_) => CREATE_ROW,
    }
}

fn rebuild(fe: &mut FrontEnd, env: &mut FeEnv, key: u32) {
    let h2h = has_h2h_row(fe, env.values);
    custom_events(env.values, env.live_events.0, &records(fe), key);
    if !fe.globe.custom_list_open {
        return;
    }
    let events = &env.live_events.0.rows;
    let rows = events.len() + 1 + usize::from(h2h);
    let mut f = fe.globe.custom_list_focus;
    let place = match f.row.filter(|_| f.moved) {
        Some(ListRow::Event(event)) => events.iter().position(|&e| e == event),
        Some(ListRow::HeadToHead) => h2h.then_some(events.len()),
        Some(ListRow::Create) => Some(rows - 1),
        None => None,
    };
    let at = place.unwrap_or(f.at).min(rows - 1);
    if rows < f.rows || f.later > 0 {
        let before = f.rows.saturating_sub(1 + usize::from(h2h));
        f.stale = (at < f.rows).then(|| param_at(at, before, h2h));
        f.later = 2;
        publish_index(fe, i32::try_from(at).unwrap_or(i32::MAX));
    } else {
        fe.publish.push(DP_DATA.into());
        if at != f.at {
            f.stale = Some(param_at(f.at, events.len(), h2h));
            publish_index(fe, i32::try_from(at).unwrap_or(i32::MAX));
        }
    }
    (f.at, f.rows) = (at, rows);
    fe.globe.custom_list_focus = f;
}

pub fn update(fe: &mut FrontEnd) {
    let f = &mut fe.globe.custom_list_focus;
    if f.later > 0 {
        f.later -= 1;
        if f.later == 0 && fe.globe.custom_list_open {
            fe.publish.push(DP_DATA.into());
        }
    }
}

pub fn numbered<'a>(fe: &FrontEnd, events: &'a [EventId]) -> &'a [EventId] {
    const STEP: usize = MAX_EVENTS / 2;
    if !fe.globe.custom_list_open {
        return &[];
    }
    let at = fe.globe.custom_list_focus.at.min(events.len().saturating_sub(1));
    let first = ((at + STEP / 2) / STEP).saturating_sub(1) * STEP;
    let rows = events.get(first..).unwrap_or_default();
    &rows[..rows.len().min(MAX_EVENTS)]
}

pub fn numbers_changed(fe: &mut FrontEnd) {
    if fe.globe.custom_list_open && fe.globe.custom_list_focus.later == 0 {
        fe.publish.push(DP_DATA.into());
    }
}

fn open(fe: &mut FrontEnd, env: &mut FeEnv, drop: u32) {
    fe.globe.custom_list_drop = drop;
    env.live_events.0.open_public(drop);
    custom_events(env.values, env.live_events.0, &records(fe), drop);
    let rows = env.live_events.0.rows.len() + 1 + usize::from(has_h2h_row(fe, env.values));
    fe.globe.custom_list_focus = ListFocus { rows, ..ListFocus::default() };
    set_open(fe, env.values, true);
}

// PORT(choice): the index 0 goes with it: the movie keeps the highlight's number over a closed list, and the next list
// may be shorter than a walked page of public events (it would open with no row). The console published none; its lists
// were a few rows.
pub fn close(fe: &mut FrontEnd, env: &mut FeEnv) {
    set_open(fe, env.values, false);
    publish_index(fe, 0);
    env.live_events.0.close_public();
}

fn records(fe: &FrontEnd) -> FeRecords<'_> {
    FeRecords { career: &fe.career, quick: &fe.quick_track.made, class: &fe.ui_drops }
}

pub fn select_node(fe: &mut FrontEnd, env: &mut FeEnv, key: u32) {
    fe.note(format!("FEGlobeNodeSelection {{{key:#010x}, 3}}; message 0x14649424 {{{key:#010x}}}"));
    super::drop_chosen(fe, env, key);
    crate::game::fe::progression::go_to_node(fe, key, 2);
    if let Some(s) = fe.globe_scene.as_mut() {
        s.select_drop(key);
    }
}

fn fctiwz(v: f64) -> i32 {
    if v.is_nan() { i32::MIN } else { v as i32 }
}

pub fn action(fe: &mut FrontEnd, env: &mut FeEnv, action: &str, param: &ActionParam) {
    match action {
        HIGHLIGHTED => highlighted(fe, env, fctiwz(param.number)),
        "A_TrackGlobalEventInfoChanged" => info_changed(fe, env, param.number as u32),
        "A_LiveEventEnterGlobalDrop" if env.values.bool(SPONSORED_TRANSITIONING) => {
            env.values.set_bool(SPONSORED_TRANSITIONING, false);
            fe.busy.release(env, crate::game::fe::busy::LEVEL);
        }
        _ => {}
    }
}

pub const SPONSORED_TRANSITIONING: u16 = 0xBC;

fn highlighted(fe: &mut FrontEnd, env: &mut FeEnv, index: i32) {
    if !fe.globe.custom_list_open || fe.globe.custom_list_focus.stale.take() == Some(index) {
        return;
    }
    let tu302 = fe.executable.runs_head_to_head();
    let events = env.live_events.0.rows.len();
    let (row, at) = match usize::try_from(index) {
        Ok(at) => (env.live_events.0.rows.get(at).map(|&event| ListRow::Event(event)), at),
        Err(_) if index == H2H_ROW => (Some(ListRow::HeadToHead), events),
        Err(_) => (Some(ListRow::Create), events + usize::from(has_h2h_row(fe, env.values))),
    };
    let f = &mut fe.globe.custom_list_focus;
    f.moved |= at != f.at;
    (f.row, f.at) = (row, at);
    env.live_events.0.focus_public(match row {
        Some(ListRow::Event(event)) => Focus::Event(event),
        Some(ListRow::HeadToHead | ListRow::Create) => Focus::End,
        None => Focus::Top,
    });
    let key = if index == CREATE_ROW || (tu302 && index == H2H_ROW) {
        if tu302 {
            env.values.set_int(ui::CREATE_H2H_EVENT, i32::from(index == H2H_ROW));
        }
        Some(fe.globe.custom_list_drop)
    } else {
        // PORT(choice): an index outside UI 0x154's keys selects nothing: the console read the vector's word at the
        // index without a bound (`0x825EBF74`…`0x825EBF80`: `slwi`, `lwzx`), memory past the keys; the index is the
        // row's `eventHighlightParam`, from a list the Flash may still show after UI 0x154 was rebuilt shorter.
        usize::try_from(index)
            .ok()
            .and_then(|i| env.values.ints(ui::CUSTOM_EVENT_KEYS).get(i))
            .map(|&k| k as u32)
            .filter(|&k| k != 0)
    };
    if let Some(key) = key {
        select_node(fe, env, key);
    }
}

fn info_changed(fe: &mut FrontEnd, env: &mut FeEnv, key: u32) {
    if fe.game_mode != 3 || !records(fe).lookup(key).valid() {
        return;
    }
    if key == fe.globe.provider_node {
        fe.note(format!("SelectedGlobeNodeMessage {{3, {key:#010x}}} (A_TrackGlobalEventInfoChanged)"));
        node_message(fe, env, Selection::Drop(key));
    }
    let status = records(fe).record(key).map_or(0, |e| e.custom_status);
    if status == 1 && (key == fe.globe.custom_list_drop || key == fe.globe.provider_node) {
        rebuild(fe, env, key);
    }
}

pub fn builder_selected(fe: &mut FrontEnd, env: &mut FeEnv, key: u32) {
    if fe.game_mode != 3 || fe.globe.custom_list_open {
        return;
    }
    if records(fe).record(key).map_or(0, |e| e.custom_status) != 2 {
        return;
    }
    let parent = env.live_events.0.generated.parent(key);
    open(fe, env, parent);
    if let Some(i) = env.values.ints(ui::CUSTOM_EVENT_KEYS).iter().position(|&k| k == i64::from(key)) {
        publish_index(fe, i32::try_from(i).unwrap_or(i32::MAX));
        let row = env.live_events.0.rows.get(i).map(|&event| ListRow::Event(event));
        let f = &mut fe.globe.custom_list_focus;
        (f.row, f.at, f.moved, f.stale) = (row, i, true, (i > 0).then_some(0));
    }
}

pub fn node_message(fe: &mut FrontEnd, env: &mut FeEnv, selection: Selection) {
    if let Selection::Drop(drop) = selection
        && let Some(focus) = super::drop_focus(&fe.career, drop)
    {
        (fe.globe.range, fe.globe.peak, fe.globe.drop) = focus;
    }
    super::live::node_selected(fe, env, selection);
    super::write_panels(fe, env);
}

pub fn custom_branch(fe: &mut FrontEnd, env: &mut FeEnv, drop: u32) {
    if !fe.globe.custom_list_open {
        open(fe, env, drop);
        fe.play_sound(2);
    } else {
        fe.play_sound(5);
        fe.go_to_screen(env, 6);
    }
}
