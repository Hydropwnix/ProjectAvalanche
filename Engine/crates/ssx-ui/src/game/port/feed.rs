//! The generated views' feeds (`crate::author::FeedDef`, `Docs/research/ui.md` §35.1): lines stacked upwards from a
//! foot, each as high as its text wraps to, with a strip fitted behind each and a panel behind them all; and the clips
//! a published field puts at the stage's other side (`crate::author::SideDef`).

use super::view::{call_method, global_path, path_from};
use crate::author::{FeedDef, FeedPanel, Logic};
use crate::avm1::builtins::R;
use crate::avm1::value::Value;
use crate::avm1::{Ctx, Fault};

/// A text field's gutter on each side in pixels (`textWidth` / `textHeight` leave it out).
const GUTTER: f64 = 2.0;
/// The most characters of a cut text tried; the providers cap theirs far below.
const MAX_BODY: usize = 1024;

/// The sides and feeds whose data object `name` was published as `value`.
pub fn publish(cx: &mut Ctx, view: &Value, logic: &Logic, name: &str, value: &Value) -> R {
    for side in logic.sides.iter().filter(|s| *s.data == *name) {
        let clip = path_from(cx, view, &side.target);
        if clip.is_nullish() {
            continue;
        }
        let right = flag(cx, value, &side.field)?;
        let x = if right { side.right } else { side.left };
        let left_edge = !right && !side.both_right;
        cx.set_member(&clip, "_x", Value::Number(f64::from(x)))?;
        let view_util = global_path(cx, "utility.ViewUtil");
        call_method(cx, &view_util, "RepositionIfSD", &[clip.clone(), Value::Bool(left_edge)])?;
        crate::game::display_class::place_side(cx, &clip, left_edge)?;
    }
    for drop in logic.drops.iter().filter(|d| *d.data == *name) {
        let clip = path_from(cx, view, &drop.target);
        if !clip.is_nullish() {
            let by = number(cx, value, &drop.field)?;
            let axis = if drop.across { "_x" } else { "_y" };
            cx.set_member(&clip, axis, Value::Number(f64::from(drop.from) + by))?;
        }
    }
    for feed in logic.feeds.iter().filter(|f| *f.data == *name) {
        lay_out(cx, view, feed, value)?;
    }
    Ok(Value::Undefined)
}

fn member(cx: &mut Ctx, of: &Value, key: &str) -> R {
    if of.is_nullish() { Ok(Value::Undefined) } else { cx.get_member(of, key) }
}

fn flag(cx: &mut Ctx, of: &Value, key: &str) -> Result<bool, Fault> {
    let v = member(cx, of, key)?;
    Ok(cx.to_bool(&v))
}

/// A number; 0 for one that is none or not finite.
fn number(cx: &mut Ctx, of: &Value, key: &str) -> Result<f64, Fault> {
    let v = member(cx, of, key)?;
    let v = cx.to_number(&v);
    Ok(if v.is_finite() { v } else { 0.0 })
}

fn string(cx: &mut Ctx, of: &Value, key: &str) -> Result<String, Fault> {
    let v = member(cx, of, key)?;
    Ok(if v.is_nullish() { String::new() } else { cx.to_string(&v)?.to_string() })
}

/// The rows from the last item upwards while they fit the feed's height, the rest hidden; the panel round them. The
/// first items that are for the `top` stand over them and keep their room: older rows give way to them.
fn lay_out(cx: &mut Ctx, view: &Value, feed: &FeedDef, value: &Value) -> R {
    let items = member(cx, value, &feed.items)?;
    let all = number(cx, &items, "length")?.max(0.0) as usize;
    let height = number(cx, value, "height")?;
    let bottom = match number(cx, value, "bottom")? {
        published if published > 0.0 => published,
        _ => f64::from(feed.bottom),
    };
    // (the rows' height so far, the room of it kept for a foot that is not there, and whether a row shows)
    let (mut used, mut kept, mut any) = (0.0, 0.0, false);
    let mut tops = Vec::new();
    for (k, row) in feed.rows.iter().enumerate().take(all) {
        let item = cx.get_member(&items, &k.to_string())?;
        let clip = path_from(cx, view, row);
        if clip.is_nullish() || !flag(cx, &item, "top")? {
            break;
        }
        let (high, line) = fill(cx, &clip, feed, &item)?;
        tops.push((clip, high, line));
    }
    let height = height - tops.iter().map(|(_, high, _)| high).sum::<f64>();
    let mut left = all - tops.len();
    for row in feed.rows.iter().skip(tops.len()).rev() {
        let clip = path_from(cx, view, row);
        if clip.is_nullish() {
            continue;
        }
        let mut shown = false;
        if left > 0 {
            let item = cx.get_member(&items, &(tops.len() + left - 1).to_string())?;
            let (high, line) = fill(cx, &clip, feed, &item)?;
            if !any && !flag(cx, &item, "foot")? {
                (used, kept) = (line, line);
            }
            shown = fits(any, used + high, height);
            if shown {
                used += high;
                any = true;
                left -= 1;
                cx.set_member(&clip, "_y", Value::Number(bottom - used))?;
            } else {
                left = 0;
            }
        }
        cx.set_member(&clip, "_visible", Value::Bool(shown))?;
    }
    for (clip, high, line) in tops.into_iter().rev() {
        if !any {
            (used, kept) = (line, line);
        }
        used += high;
        any = true;
        cx.set_member(&clip, "_y", Value::Number(bottom - used))?;
        cx.set_member(&clip, "_visible", Value::Bool(true))?;
    }
    let panel = path_from(cx, view, &feed.panel.target);
    if !panel.is_nullish() {
        let shown = any && flag(cx, value, &feed.panel.shown)?;
        if shown {
            let margin = f64::from(feed.panel.margin);
            cx.set_member(&panel, "_y", Value::Number(bottom - used - margin))?;
            let alpha = number(cx, value, "panelAlpha")?;
            let under = if flag(cx, value, "bPanelRows")? { kept } else { 0.0 };
            stretch(cx, &panel, &feed.panel, used - under + 2.0 * margin, alpha)?;
        }
        cx.set_member(&panel, "_visible", Value::Bool(shown))?;
    }
    Ok(Value::Undefined)
}

/// The rows with one more reach `total` pixels up and still fit. The newest one always shows: a line higher than the
/// feed would otherwise empty it.
fn fits(any: bool, total: f64, height: f64) -> bool {
    !any || total <= height
}

/// The panel's children for a panel `height` high, its fills at `alpha` percent.
fn stretch(cx: &mut Ctx, panel: &Value, def: &FeedPanel, height: f64, alpha: f64) -> R {
    for name in &def.grow {
        let clip = path_from(cx, panel, name);
        let y = number(cx, &clip, "_y")?;
        cx.set_member(&clip, "_height", Value::Number((height - y).max(0.0)))?;
    }
    for name in &def.foot {
        let clip = path_from(cx, panel, name);
        let own = number(cx, &clip, "_height")?;
        cx.set_member(&clip, "_y", Value::Number(height - own))?;
    }
    for name in &def.fill {
        let clip = path_from(cx, panel, name);
        cx.set_member(&clip, "_alpha", Value::Number(alpha))?;
    }
    Ok(Value::Undefined)
}

/// A row's text, its strip and bars behind it and its alpha: how high the row is, and how high one of a single line at
/// the same text size.
fn fill(cx: &mut Ctx, row: &Value, feed: &FeedDef, item: &Value) -> Result<(f64, f64), Fault> {
    let field = path_from(cx, row, &feed.text);
    let (head, body, tail) = (string(cx, item, "head")?, string(cx, item, "body")?, string(cx, item, "tail")?);
    let body: Vec<char> = body.chars().take(MAX_BODY).collect();
    let gap = f64::from(feed.gap);
    let size = number(cx, item, "size")?;
    // (the hanging indent: every line but the paragraph's first)
    let hang = Value::Object(cx.new_object());
    cx.set_member(&hang, "blockIndent", Value::Number(f64::from(feed.hang)))?;
    cx.set_member(&hang, "indent", Value::Number(-f64::from(feed.hang)))?;
    let html = |cx: &mut Ctx, text: &str| -> Result<f64, Fault> {
        cx.set_member(&field, "htmlText", Value::str(text))?;
        call_method(cx, &field, "setTextFormat", std::slice::from_ref(&hang))?;
        number(cx, &field, "textHeight")
    };
    let set = |cx: &mut Ctx, text: &str| html(cx, &row_html(size, &head, text, &tail));
    // (without the tail: a shared event's has lines of its own)
    let line = html(cx, &row_html(size, "", "\u{2026}", ""))?;
    let whole: String = body.iter().collect();
    let mut high = set(cx, &whole)?;
    let lines = number(cx, item, "lines")?;
    // (half a line more than the most: the heights are whole lines')
    let most = line * (lines + 0.5);
    if lines > 0.0 && high > most {
        let kept = longest(body.len(), |n| Ok(set(cx, &cut(&body, n))? <= most))?;
        high = set(cx, &cut(&body, kept))?;
    }
    let width = number(cx, &field, "textWidth")?;
    let strip = path_from(cx, row, &feed.strip);
    let alpha = number(cx, item, "strip")?;
    cx.set_member(&strip, "_visible", Value::Bool(alpha > 0.0))?;
    cx.set_member(&strip, "_alpha", Value::Number(alpha))?;
    // the text's left margin in the row on its right as well
    let margin = number(cx, &field, "_x")? + GUTTER;
    cx.set_member(&strip, "_width", Value::Number(width + 2.0 * margin))?;
    cx.set_member(&strip, "_height", Value::Number(high + gap))?;
    let shown = string(cx, item, "bar")?;
    for name in &feed.bars {
        let bar = path_from(cx, row, name);
        cx.set_member(&bar, "_visible", Value::Bool(*name == shown))?;
        cx.set_member(&bar, "_height", Value::Number(high + gap))?;
    }
    let entry = path_from(cx, row, &feed.entry);
    let typed = flag(cx, item, "entry")?;
    cx.set_member(&entry, "_visible", Value::Bool(typed))?;
    cx.set_member(&entry, "_height", Value::Number(high + gap))?;
    let alpha = member(cx, item, "alpha")?;
    cx.set_member(row, "_alpha", alpha)?;
    Ok((high + gap, line + gap))
}

/// A row's HTML: the body is the player's own text, escaped, so that its `<`, `>` and `&` are drawn as typed and no
/// markup of it is read; the head and the tail are the provider's markup. All of it at `size` points (0: the text
/// field's own size), given here and not in the provider's markup, so that a line is measured at the size it is drawn.
pub fn row_html(size: f64, head: &str, body: &str, tail: &str) -> String {
    let row = format!("{head}{}{tail}", crate::author::escape(body));
    if size > 0.0 { format!("<font size=\"{size}\">{row}</font>") } else { row }
}

/// The first `n` characters without a space at their end, and an ellipsis.
fn cut(body: &[char], n: usize) -> String {
    let kept: String = body.iter().take(n).collect();
    format!("{}\u{2026}", kept.trim_end())
}

/// The most of 0 … `n` that `fits` (0 without asking), found by halving: more characters never take fewer lines.
fn longest(n: usize, mut fits: impl FnMut(usize) -> Result<bool, Fault>) -> Result<usize, Fault> {
    let (mut lo, mut hi) = (0, n);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if fits(mid)? { lo = mid } else { hi = mid }
    }
    Ok(lo)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(rows: &[&str]) -> FeedDef {
        FeedDef {
            pos: Default::default(),
            data: "dp".into(),
            items: "lines".into(),
            rows: rows.iter().map(|r| r.to_string()).collect(),
            text: "text".into(),
            strip: "strip".into(),
            bars: Vec::new(),
            entry: "entry".into(),
            bottom: 600.0,
            gap: 2.0,
            hang: 0.0,
            panel: FeedPanel {
                target: "panel".into(),
                shown: "bPanel".into(),
                grow: vec!["fill".into()],
                foot: Vec::new(),
                fill: Vec::new(),
                margin: 5.0,
            },
        }
    }

    fn object(cx: &mut Ctx, members: Vec<(&str, Value)>) -> Value {
        let o = Value::Object(cx.new_object());
        for (name, v) in members {
            cx.set_member(&o, name, v).unwrap();
        }
        o
    }

    #[test]
    fn the_newest_line_always_shows_and_older_ones_while_they_fit() {
        assert!(fits(false, 28.0, 200.0) && fits(true, 200.0, 200.0));
        assert!(!fits(true, 201.0, 200.0));
        assert!(fits(false, 900.0, 200.0), "the newest is never left out");
        assert!(!fits(true, f64::NAN, 200.0));
    }

    /// The room of the foot that is not there is kept under the rows; the panel has it in it, or ends over it with
    /// `bPanelRows`. The rows stand at the same place either way.
    #[test]
    fn the_panel_ends_under_its_rows_or_under_the_empty_foot() {
        let mut lib = ssx_gfx::testkit::empty_lib();
        let (mut vm, mut player) = (crate::avm1::Vm::new(), crate::display::Player::new());
        let mut cx = vm.ctx(&mut lib, &mut player);
        let def = feed(&["row0", "row1"]);
        // (a line's text is 20 high; the row with its gap 22)
        let mut laid = |foot: bool, rows_only: bool| {
            let cx = &mut cx;
            let rows: Vec<Value> = (0..2)
                .map(|_| {
                    let text = object(cx, vec![("textHeight", Value::Number(20.0))]);
                    let (strip, entry) = (object(cx, Vec::new()), object(cx, Vec::new()));
                    object(cx, vec![("text", text), ("strip", strip), ("entry", entry)])
                })
                .collect();
            let fill = object(cx, vec![("_y", Value::Number(0.0))]);
            let panel = object(cx, vec![("fill", fill.clone())]);
            let view = object(cx, vec![("row0", rows[0].clone()), ("row1", rows[1].clone()), ("panel", panel.clone())]);
            let last = object(cx, vec![("body", Value::str("a line")), ("foot", Value::Bool(foot))]);
            let lines = Value::Object(cx.new_array(vec![last]));
            let value = object(
                cx,
                vec![
                    ("lines", lines),
                    ("height", Value::Number(200.0)),
                    ("bPanel", Value::Bool(true)),
                    ("bPanelRows", Value::Bool(rows_only)),
                ],
            );
            lay_out(cx, &view, &def, &value).unwrap();
            let (row, top) = (number(cx, &rows[1], "_y").unwrap(), number(cx, &panel, "_y").unwrap());
            (row, top, top + number(cx, &fill, "_height").unwrap())
        };
        assert_eq!(laid(true, false), (578.0, 573.0, 605.0), "the entry at the foot");
        assert_eq!(laid(false, false), (556.0, 551.0, 605.0), "no entry: its place is empty in the panel");
        assert_eq!(laid(false, true), (556.0, 551.0, 583.0), "or under it");
        assert_eq!(laid(true, true), (578.0, 573.0, 605.0));
    }

    /// The tabs and the number of the riders stay over the lines when those need more room than there is.
    #[test]
    fn the_top_items_keep_their_rows_and_older_lines_give_way() {
        let mut lib = ssx_gfx::testkit::empty_lib();
        let (mut vm, mut player) = (crate::avm1::Vm::new(), crate::display::Player::new());
        let mut cx = vm.ctx(&mut lib, &mut player);
        let names = ["row0", "row1", "row2", "row3", "row4"];
        let def = feed(&names);
        // (a row with its gap is 22 high; `lines` rows after `tops` ones, the last the entry)
        let mut laid = |tops: usize, lines: usize, height: f64| {
            let cx = &mut cx;
            let mut members = Vec::new();
            let rows: Vec<Value> = (names.iter())
                .map(|_| {
                    let text = object(cx, vec![("textHeight", Value::Number(20.0))]);
                    let (strip, entry) = (object(cx, Vec::new()), object(cx, Vec::new()));
                    object(cx, vec![("text", text), ("strip", strip), ("entry", entry)])
                })
                .collect();
            members.extend(names.iter().zip(&rows).map(|(name, row)| (*name, row.clone())));
            let fill = object(cx, vec![("_y", Value::Number(0.0))]);
            let panel = object(cx, vec![("fill", fill)]);
            members.push(("panel", panel));
            let view = object(cx, members);
            let items = (0..tops + lines)
                .map(|n| {
                    let (top, foot) = (Value::Bool(n < tops), Value::Bool(n + 1 == tops + lines));
                    object(cx, vec![("body", Value::str("a line")), ("top", top), ("foot", foot)])
                })
                .collect();
            let lines = Value::Object(cx.new_array(items));
            let value = object(cx, vec![("lines", lines), ("height", Value::Number(height))]);
            lay_out(cx, &view, &def, &value).unwrap();
            let at = |row: &Value| {
                let shown = flag(cx, row, "_visible").unwrap();
                shown.then(|| number(cx, row, "_y").unwrap())
            };
            rows.iter().map(at).collect::<Vec<_>>()
        };
        let all = [Some(490.0), Some(512.0), Some(534.0), Some(556.0), Some(578.0)];
        assert_eq!(laid(2, 3, 200.0), all, "room for every item: in their order");
        assert_eq!(
            laid(2, 3, 90.0),
            [Some(512.0), Some(534.0), None, Some(556.0), Some(578.0)],
            "the oldest line gives way"
        );
        assert_eq!(laid(2, 9, 200.0), all, "more lines than rows");
        assert_eq!(
            laid(2, 1, 200.0),
            [Some(534.0), Some(556.0), None, None, Some(578.0)],
            "no line yet: right over the entry"
        );
        assert_eq!(laid(0, 3, 200.0), [None, None, Some(534.0), Some(556.0), Some(578.0)], "without them as before");
    }

    #[test]
    fn a_long_text_is_cut_where_it_still_fits() {
        for (n, most) in [(0, 0), (1, 0), (2, 1), (10, 7), (200, 33), (200, 0), (200, 198)] {
            let got = longest(n, |k| Ok(k <= most));
            assert!(got.is_ok_and(|k| k == most.min(n.saturating_sub(1))), "{n} {most}");
        }
        let body: Vec<char> = "one two three".chars().collect();
        assert_eq!((cut(&body, 4).as_str(), cut(&body, 0).as_str()), ("one\u{2026}", "\u{2026}"));
    }
}
