use super::view::{call_method, global_path, path_from};
use crate::author::{FeedDef, FeedPanel, Logic};
use crate::avm1::builtins::R;
use crate::avm1::value::Value;
use crate::avm1::{Ctx, Fault};

const GUTTER: f64 = 2.0;
const MAX_BODY: usize = 1024;

pub fn publish(cx: &mut Ctx, view: &Value, logic: &Logic, name: &str, value: &Value) -> R {
    for side in logic.sides.iter().filter(|s| *s.data == *name) {
        let clip = path_from(cx, view, &side.target);
        if clip.is_nullish() {
            continue;
        }
        let right = flag(cx, value, &side.field)?;
        let x = if right { side.right } else { side.left };
        cx.set_member(&clip, "_x", Value::Number(f64::from(x)))?;
        let view_util = global_path(cx, "utility.ViewUtil");
        call_method(cx, &view_util, "RepositionIfSD", &[clip.clone(), Value::Bool(!right)])?;
        crate::game::display_class::place_side(cx, &clip, !right)?;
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

fn number(cx: &mut Ctx, of: &Value, key: &str) -> Result<f64, Fault> {
    let v = member(cx, of, key)?;
    let v = cx.to_number(&v);
    Ok(if v.is_finite() { v } else { 0.0 })
}

fn string(cx: &mut Ctx, of: &Value, key: &str) -> Result<String, Fault> {
    let v = member(cx, of, key)?;
    Ok(if v.is_nullish() { String::new() } else { cx.to_string(&v)?.to_string() })
}

fn lay_out(cx: &mut Ctx, view: &Value, feed: &FeedDef, value: &Value) -> R {
    let items = member(cx, value, &feed.items)?;
    let mut left = number(cx, &items, "length")?.max(0.0) as usize;
    let height = number(cx, value, "height")?;
    let bottom = match number(cx, value, "bottom")? {
        published if published > 0.0 => published,
        _ => f64::from(feed.bottom),
    };
    let (mut used, mut any) = (0.0, false);
    for row in feed.rows.iter().rev() {
        let clip = path_from(cx, view, row);
        if clip.is_nullish() {
            continue;
        }
        let mut shown = false;
        if left > 0 {
            let item = cx.get_member(&items, &(left - 1).to_string())?;
            let (high, line) = fill(cx, &clip, feed, &item)?;
            if !any && !flag(cx, &item, "foot")? {
                used = line;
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
    let panel = path_from(cx, view, &feed.panel.target);
    if !panel.is_nullish() {
        let shown = any && flag(cx, value, &feed.panel.shown)?;
        if shown {
            let margin = f64::from(feed.panel.margin);
            cx.set_member(&panel, "_y", Value::Number(bottom - used - margin))?;
            let alpha = number(cx, value, "panelAlpha")?;
            stretch(cx, &panel, &feed.panel, used + 2.0 * margin, alpha)?;
        }
        cx.set_member(&panel, "_visible", Value::Bool(shown))?;
    }
    Ok(Value::Undefined)
}

fn fits(any: bool, total: f64, height: f64) -> bool {
    !any || total <= height
}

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

fn fill(cx: &mut Ctx, row: &Value, feed: &FeedDef, item: &Value) -> Result<(f64, f64), Fault> {
    let field = path_from(cx, row, &feed.text);
    let (head, body, tail) = (string(cx, item, "head")?, string(cx, item, "body")?, string(cx, item, "tail")?);
    let body: Vec<char> = body.chars().take(MAX_BODY).collect();
    let gap = f64::from(feed.gap);
    let hang = Value::Object(cx.new_object());
    cx.set_member(&hang, "blockIndent", Value::Number(f64::from(feed.hang)))?;
    cx.set_member(&hang, "indent", Value::Number(-f64::from(feed.hang)))?;
    let html = |cx: &mut Ctx, text: &str| -> Result<f64, Fault> {
        cx.set_member(&field, "htmlText", Value::str(text))?;
        call_method(cx, &field, "setTextFormat", std::slice::from_ref(&hang))?;
        number(cx, &field, "textHeight")
    };
    let set = |cx: &mut Ctx, text: &str| html(cx, &row_html(&head, text, &tail));
    let line = html(cx, "\u{2026}")?;
    let whole: String = body.iter().collect();
    let mut high = set(cx, &whole)?;
    let lines = number(cx, item, "lines")?;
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

pub fn row_html(head: &str, body: &str, tail: &str) -> String {
    format!("{head}{}{tail}", crate::author::escape(body))
}

fn cut(body: &[char], n: usize) -> String {
    let kept: String = body.iter().take(n).collect();
    format!("{}\u{2026}", kept.trim_end())
}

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

    #[test]
    fn the_newest_line_always_shows_and_older_ones_while_they_fit() {
        assert!(fits(false, 28.0, 200.0) && fits(true, 200.0, 200.0));
        assert!(!fits(true, 201.0, 200.0));
        assert!(fits(false, 900.0, 200.0), "the newest is never left out");
        assert!(!fits(true, f64::NAN, 200.0));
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
