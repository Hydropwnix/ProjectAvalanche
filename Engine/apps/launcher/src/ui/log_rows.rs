use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{Context, Id};

use super::css::{self, Type};
use super::line_break;
use super::style::Family;

// PORT(choice): a log's lines wrapped in its box as `white-space: pre-wrap; overflow-wrap: anywhere` would: each line
// of the log starts a row, its spaces kept and a tab as 8 of them, broken where UAX #14 allows and inside a word wider
// than the box (a path, a URL) after its last grapheme cluster that fits, the spaces at a row's end hanging; the
// approved mockup's `.log` (styles.css: mono 12 px / 1.6 --fg-3, padding 10 12) holds one short line and sets no
// white-space rule, and a log's lines must stay lines. Before, a long line ran past the box (Settings) or was cut with
// "…" (Hosting). A line longer than 4096 characters shows its first 4096 and "…" (the game's own output is not bounded
// per line; wrapping a line costs measures in its length). What is copied stays the log's own text. The console had no
// launcher.
pub const LINE_MAX: usize = 4096;
const TAB: &str = "        ";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Look {
    width: u32,
    family: Family,
    weight: u16,
    size: u32,
    spacing: u32,
}

impl Look {
    fn of(width: f32, ty: &Type) -> Self {
        Self {
            width: width.to_bits(),
            family: ty.family,
            weight: ty.weight,
            size: ty.size.to_bits(),
            spacing: ty.spacing.to_bits(),
        }
    }
}

#[derive(Debug, Default)]
pub struct Rows {
    pub rows: Vec<String>,
    pub starts: Vec<usize>,
}

#[derive(Clone)]
struct Set {
    look: Look,
    lines: Vec<String>,
    rows: Arc<Rows>,
}

type Line = (Arc<[String]>, u64);

#[derive(Clone, Default)]
struct Cache {
    logs: Vec<Set>,
    lines: HashMap<(Look, String), Line>,
    settings: u64,
}

const KEPT_LOGS: usize = 12;
const KEPT_SETTINGS: u64 = 32;

fn id() -> Id {
    Id::new("log rows")
}

pub fn rows<'a, I>(ctx: &Context, lines: I, width: f32, ty: &Type) -> Arc<Rows>
where
    I: IntoIterator<Item = &'a str>,
    I::IntoIter: Clone,
{
    let look = Look::of(width, ty);
    let lines = lines.into_iter();
    let count = lines.clone().count();
    let same = |set: &Set| {
        set.look == look && set.lines.len() == count && set.lines.iter().zip(lines.clone()).all(|(a, b)| a == b)
    };
    let kept = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<Cache>(id());
        let at = cache.logs.iter().position(same)?;
        let set = cache.logs.remove(at);
        let rows = Arc::clone(&set.rows);
        cache.logs.push(set);
        Some(rows)
    });
    if let Some(rows) = kept {
        return rows;
    }
    let (mut memo, setting) = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<Cache>(id());
        cache.settings += 1;
        (std::mem::take(&mut cache.lines), cache.settings)
    });
    let mut rows = Rows::default();
    for line in lines.clone() {
        rows.starts.push(rows.rows.len());
        let key = (look, line.to_owned());
        let set = match memo.get_mut(&key) {
            Some((set, used)) => {
                *used = setting;
                Arc::clone(set)
            }
            None => {
                let set: Arc<[String]> = wrap(ctx, line, width, ty).into();
                memo.insert(key, (Arc::clone(&set), setting));
                set
            }
        };
        rows.rows.extend(set.iter().cloned());
    }
    memo.retain(|_, (_, used)| setting - *used < KEPT_SETTINGS);
    let rows = Arc::new(rows);
    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<Cache>(id());
        cache.lines = memo;
        cache.logs.push(Set { look, lines: lines.map(str::to_owned).collect(), rows: Arc::clone(&rows) });
        if cache.logs.len() > KEPT_LOGS {
            cache.logs.remove(0);
        }
    });
    rows
}

fn wrap(ctx: &Context, line: &str, width: f32, ty: &Type) -> Vec<String> {
    let mut source: String = line.chars().take(LINE_MAX).collect::<String>().replace('\t', TAB);
    if line.chars().nth(LINE_MAX).is_some() {
        source.push('\u{2026}');
    }
    let measure = |r: std::ops::Range<usize>| css::width(ctx, &source[r], ty);
    let ranges = line_break::fill(&source, width, true, measure);
    if ranges.is_empty() {
        return vec![String::new()];
    }
    ranges.into_iter().map(|r| source[r].to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{LINE_MAX, rows};
    use crate::ui::css::Type;
    use crate::ui::test_pass as pass;

    const LOG: Type = Type::mono(400, 12.0).line(19.2);

    #[test]
    fn a_log_is_set_once_for_its_look() {
        let ctx = pass::ctx();
        let log = pass::long_log();
        let a = rows(&ctx, log.lines(), 300.0, &LOG);
        let b = rows(&ctx, log.lines(), 300.0, &LOG);
        assert!(Arc::ptr_eq(&a, &b));
        let c = rows(&ctx, log.lines(), 200.0, &LOG);
        assert!(c.rows.len() > a.rows.len());
        assert_eq!(c.starts.len(), log.lines().count());
        let more = format!("{log}\nand one more");
        let d = rows(&ctx, more.lines(), 300.0, &LOG);
        assert_eq!(&d.rows[..a.rows.len()], &a.rows[..]);
        assert_eq!(d.rows.last().map(String::as_str), Some("and one more"));
        assert_eq!(d.starts.last(), Some(&a.rows.len()));
    }

    #[test]
    fn empty_lines_tabs_and_a_line_without_end() {
        let ctx = pass::ctx();
        let r = rows(&ctx, ["a", "", "\tb"], 300.0, &LOG);
        assert_eq!(&r.rows[..], ["a", "", "        b"]);
        assert_eq!(r.starts, [0, 1, 2]);
        let endless = "x".repeat(1_000_000);
        let r = rows(&ctx, [endless.as_str()], 300.0, &LOG);
        assert_eq!(r.rows.iter().map(|row| row.chars().count()).sum::<usize>(), LINE_MAX + 1);
        assert!(r.rows.last().is_some_and(|row| row.ends_with('\u{2026}')));
    }
}
