use std::borrow::Cow;
use std::sync::LazyLock;

use aho_corasick::AhoCorasick;
use unicode_normalization::char::decompose_compatible;

#[cfg(test)]
mod tests;

// PORT(choice): all six languages' lists for every player, as players write in their own language whatever the game's
// is; the words are slurs, severe insults and explicit sexual words, mild ones stay. The console had no text chat.
const LISTS: [&str; 6] = [
    include_str!("../../../../assets/chat/words/english.txt"),
    include_str!("../../../../assets/chat/words/french.txt"),
    include_str!("../../../../assets/chat/words/german.txt"),
    include_str!("../../../../assets/chat/words/italian.txt"),
    include_str!("../../../../assets/chat/words/spanish.txt"),
    include_str!("../../../../assets/chat/words/japanese.txt"),
];
const ALLOWED: &str = include_str!("../../../../assets/chat/words/allowed.txt");

// PORT(choice): one asterisk for each character of the word, so the line keeps its length and its wrapping (Overwatch
// and most chats do the same); separators inside a spelled-out word are masked with it. The console had no text chat.
const MASK: char = '*';

pub fn mask(line: &str) -> Cow<'_, str> {
    static SHIPPED: LazyLock<Filter> =
        LazyLock::new(|| Filter::new(&LISTS, ALLOWED).expect("the compiled-in word lists build (tested)"));
    SHIPPED.mask(line)
}

// PORT(choice): the common ones; `1` and `!` are only `i`, `!` only between two letters (at a word's end it is an
// exclamation mark). At least half of a word found this way must be real letters, so numbers and prices stay.
fn stand_in(c: char) -> Option<char> {
    Some(match c {
        '@' | '4' => 'a',
        '3' => 'e',
        '1' | '!' => 'i',
        '0' => 'o',
        '$' | '5' => 's',
        '7' => 't',
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug)]
struct Cell {
    c: char,
    marked: bool,
    at: usize,
    last: usize,
}

#[derive(Clone, Copy, Debug)]
struct Run {
    c: char,
    count: usize,
    marked: bool,
    stand_in: bool,
    first: usize,
    last: usize,
    begins: bool,
    ends: bool,
}

const GAP: char = ' ';
const BREAK: char = '\n';

fn unseen(c: char) -> bool {
    matches!(c, '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}')
}

fn fold(text: &str) -> Vec<Cell> {
    let mut out: Vec<Cell> = Vec::with_capacity(text.len());
    for (at, c) in text.chars().enumerate().filter(|&(_, c)| !unseen(c)) {
        decompose_compatible(c, |d| {
            if matches!(d, '\u{300}'..='\u{36F}') {
                if let Some(cell) = out.last_mut() {
                    cell.marked |= matches!(d, '\u{303}' | '\u{308}');
                    cell.last = at;
                }
                return;
            }
            let plain =
                |s: &str, out: &mut Vec<Cell>| out.extend(s.chars().map(|c| Cell { c, marked: false, at, last: at }));
            match d {
                'ß' | 'ẞ' => plain("ss", &mut out),
                'æ' | 'Æ' => plain("ae", &mut out),
                'œ' | 'Œ' => plain("oe", &mut out),
                'ø' | 'Ø' => plain("o", &mut out),
                'ł' | 'Ł' => plain("l", &mut out),
                'đ' | 'Đ' => plain("d", &mut out),
                'ı' => plain("i", &mut out),
                _ => out.extend(d.to_lowercase().next().map(|c| Cell { c, marked: false, at, last: at })),
            }
        });
    }
    out
}

fn kana_or_kanji(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}')
}

fn katakana(c: char) -> bool {
    matches!(c, '\u{30A1}'..='\u{30FA}' | '\u{30FC}') || voicing(c)
}

fn voicing(c: char) -> bool {
    matches!(c, '\u{3099}' | '\u{309A}')
}

fn runs(cells: &[Cell], signs: bool) -> Vec<Run> {
    let letter = |k: usize| cells.get(k).is_some_and(|x| x.c.is_alphabetic() || voicing(x.c));
    let mut out: Vec<Run> = Vec::with_capacity(cells.len());
    for (k, cell) in cells.iter().enumerate() {
        let sign = if signs && !letter(k) { stand_in(cell.c) } else { None };
        let between = || k > 0 && (letter(k - 1) || stand_in(cells[k - 1].c).is_some()) && letter(k + 1);
        let sign = sign.filter(|_| cell.c != '!' || between());
        let c = match sign {
            Some(c) => c,
            None if letter(k) => cell.c,
            None => {
                let c = if matches!(cell.c, '.' | ',' | ';' | ':' | '!' | '?' | '\u{3001}' | '\u{3002}') {
                    BREAK
                } else {
                    GAP
                };
                let (space, apostrophe) = (cell.c.is_whitespace(), matches!(cell.c, '\'' | '\u{2019}'));
                match out.last_mut() {
                    Some(r) if matches!(r.c, GAP | BREAK) => {
                        r.last = cell.last;
                        r.begins |= space;
                        r.ends &= apostrophe;
                        if c == BREAK {
                            r.c = BREAK;
                        }
                    }
                    _ => out.push(Run {
                        c,
                        count: 1,
                        marked: false,
                        stand_in: false,
                        first: cell.at,
                        last: cell.last,
                        begins: space,
                        ends: apostrophe,
                    }),
                }
                continue;
            }
        };
        let begins = match out.last_mut() {
            Some(r) if r.c == c => {
                (r.count, r.last) = (r.count + 1, cell.last);
                r.marked |= cell.marked;
                r.stand_in &= sign.is_some();
                continue;
            }
            Some(r) if !matches!(r.c, GAP | BREAK) => {
                r.ends = false;
                false
            }
            _ => true,
        };
        out.push(Run {
            c,
            count: 1,
            marked: cell.marked,
            stand_in: sign.is_some(),
            first: cell.at,
            last: cell.last,
            begins,
            ends: true,
        });
    }
    out
}

fn joined(runs: &[Run]) -> Vec<Run> {
    let single = |r: Option<&Run>| r.is_some_and(|r| r.begins && r.ends);
    let mut out: Vec<Run> = Vec::with_capacity(runs.len());
    for (k, r) in runs.iter().enumerate() {
        if !matches!(r.c, GAP | BREAK) {
            match out.last_mut() {
                Some(l) if l.c == r.c => {
                    (l.count, l.last, l.ends) = (l.count + r.count, r.last, r.ends);
                    l.marked |= r.marked;
                    l.stand_in &= r.stand_in;
                }
                _ => out.push(*r),
            }
        } else if (r.begins || r.ends) && !(k > 0 && single(runs.get(k - 1)) && single(runs.get(k + 1))) {
            out.push(Run { c: BREAK, ..*r });
        }
    }
    out
}

#[derive(Debug)]
struct Word {
    runs: Vec<(char, usize, bool)>,
    open: bool,
    allowed: bool,
}

impl Word {
    fn written(&self, text: &[Run]) -> bool {
        let other = |c: char| !matches!(c, 'a' | 'e' | 'i' | 'o' | 'u') && !kana_or_kanji(c);
        text.iter().zip(&self.runs).enumerate().all(|(k, (r, &(c, count, marked)))| {
            let as_often = if self.allowed {
                r.count == count
            } else {
                let inside = k > 0 && k + 1 < text.len() && !(r.begins && r.ends);
                r.count >= count && !(count == 1 && r.count == 2 && other(c) && inside)
            };
            as_often && (r.marked || !marked)
        })
    }
}

#[derive(Debug)]
struct Filter {
    words: Vec<Word>,
    automaton: AhoCorasick,
}

impl Filter {
    fn new(lists: &[&str], allowed: &str) -> Result<Self, String> {
        let (mut words, mut texts) = (Vec::new(), Vec::new());
        let lines = lists.iter().flat_map(|l| l.lines()).map(|l| (l, false));
        for (line, allowed) in lines.chain(allowed.lines().map(|l| (l, true))) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (head, forms) = line.split_once(':').unwrap_or((line, ""));
            for form in std::iter::once(head).chain(forms.split(',').filter(|_| !forms.is_empty())) {
                let form = form.trim();
                let inner = form.strip_prefix('*').and_then(|f| f.strip_suffix('*'));
                let whole = runs(&fold(inner.unwrap_or(form)), false);
                if whole.iter().filter(|r| r.c != GAP).count() < 2 || whole.iter().any(|r| r.c == BREAK) {
                    return Err(format!("{line:?}: {form:?} is no word"));
                }
                let one = joined_phrase(&whole);
                for runs in std::iter::once(whole).chain(one) {
                    texts.push(runs.iter().map(|r| r.c).collect::<String>());
                    let runs = runs.iter().map(|r| (r.c, r.count, r.marked)).collect();
                    words.push(Word { runs, open: inner.is_some(), allowed });
                }
            }
        }
        let automaton = AhoCorasick::new(&texts).map_err(|e| e.to_string())?;
        Ok(Self { words, automaton })
    }

    fn mask<'a>(&self, line: &'a str) -> Cow<'a, str> {
        let cells = fold(line);
        let mut found = Found::default();
        for signs in [false, true] {
            if signs && !cells.iter().any(|x| stand_in(x.c).is_some()) {
                break;
            }
            let words = runs(&cells, signs);
            self.search(&words, false, &mut found);
            self.search(&joined(&words), true, &mut found);
        }
        let hidden = found.hidden(line.chars().count());
        if !hidden.contains(&true) {
            return Cow::Borrowed(line);
        }
        Cow::Owned(line.chars().zip(hidden).map(|(c, h)| if h { MASK } else { c }).collect())
    }

    fn search(&self, text: &[Run], pieces: bool, found: &mut Found) {
        let mut letters = String::with_capacity(text.len());
        let mut run_at = Vec::with_capacity(text.len());
        for (k, r) in text.iter().enumerate() {
            letters.push(r.c);
            run_at.resize(letters.len(), k);
        }
        let gap = |r: &Run| matches!(r.c, GAP | BREAK);
        let one = |k: usize| {
            let (a, b) = (&text[k - 1], &text[k]);
            !gap(a) && !gap(b) && kana_or_kanji(a.c) == kana_or_kanji(b.c)
        };
        let mut start: Vec<usize> = Vec::with_capacity(text.len());
        for k in 0..text.len() {
            start.push(if k > 0 && one(k) { start[k - 1] } else { k });
        }
        let mut end: Vec<usize> = (0..text.len()).collect();
        for k in (1..text.len()).rev() {
            if one(k) {
                end[k - 1] = end[k];
            }
        }
        for m in self.automaton.find_overlapping_iter(&letters) {
            let word = &self.words[m.pattern().as_usize()];
            let (Some(&a), Some(&b)) = (run_at.get(m.start()), run_at.get(m.end() - 1)) else { continue };
            let here = &text[a..=b];
            let signs = here.iter().filter(|r| r.stand_in).count();
            if !word.written(here) || signs * 2 > here.len() {
                continue;
            }
            let bounded = if pieces {
                here[0].begins && here[here.len() - 1].ends && here[..here.len() - 1].iter().any(|r| r.ends)
            } else {
                (word.open || edge(a.checked_sub(1).map(|k| text[k].c), here[0].c))
                    && (word.open || edge(text.get(b + 1).map(|r| r.c), here[here.len() - 1].c))
            };
            if !bounded || text.get(b + 1).is_some_and(|r| voicing(r.c)) {
                continue;
            }
            let (from, to) = (text[a].first, text[b].last);
            if word.allowed {
                found.allowed.push((from, to));
            } else if word.open && !pieces {
                found.bad.push(((from, to), (text[start[a]].first, text[end[b]].last)));
            } else {
                found.bad.push(((from, to), (from, to)));
            }
        }
    }
}

// PORT(choice): katakana is what Japanese writes loan words in, each in one stretch: a listed word inside a longer
// stretch is another word's part (パチンコ, ワンマンコンサート). The console had no text chat.
fn edge(outside: Option<char>, inside: char) -> bool {
    match outside {
        None | Some(GAP | BREAK) => true,
        Some(o) if kana_or_kanji(o) || voicing(o) => !(katakana(o) && katakana(inside)),
        Some(_) => kana_or_kanji(inside) || voicing(inside),
    }
}

fn joined_phrase(runs: &[Run]) -> Option<Vec<Run>> {
    if !runs.iter().any(|r| r.c == GAP) {
        return None;
    }
    let mut out: Vec<Run> = Vec::new();
    for r in runs.iter().filter(|r| r.c != GAP) {
        match out.last_mut() {
            Some(l) if l.c == r.c => l.count += r.count,
            _ => out.push(*r),
        }
    }
    Some(out)
}

#[derive(Default)]
struct Found {
    bad: Vec<((usize, usize), (usize, usize))>,
    allowed: Vec<(usize, usize)>,
}

impl Found {
    fn hidden(&self, count: usize) -> Vec<bool> {
        let mut reach = vec![None; count];
        for &(a, b) in &self.allowed {
            reach[a] = reach[a].max(Some(b));
        }
        for k in 1..count {
            reach[k] = reach[k].max(reach[k - 1]);
        }
        let (mut begin, mut end) = (vec![0usize; count], vec![0usize; count]);
        for &((a, b), (from, to)) in &self.bad {
            if reach[a] < Some(b) {
                begin[from] += 1;
                end[to] += 1;
            }
        }
        let mut open = 0;
        let mut out = Vec::with_capacity(count);
        for k in 0..count {
            open += begin[k];
            out.push(open > 0);
            open -= end[k];
        }
        out
    }
}
