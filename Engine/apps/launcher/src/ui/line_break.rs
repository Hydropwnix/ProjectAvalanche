use std::ops::Range;

use icu_properties::CodePointMapData;
use icu_properties::props::LineBreak;
use icu_segmenter::options::LineBreakOptions;
use icu_segmenter::{GraphemeClusterSegmenter, LineSegmenter};

fn collapsible(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

pub fn collapse<T: Copy>(chars: impl IntoIterator<Item = (char, T)>) -> Vec<(char, T)> {
    let mut out: Vec<(char, T)> = Vec::new();
    for (c, owner) in chars {
        if !collapsible(c) {
            out.push((c, owner));
        } else if out.last().is_some_and(|(last, _)| *last != ' ') {
            out.push((' ', owner));
        }
    }
    out
}

pub fn collapse_str(text: &str) -> String {
    collapse(text.chars().map(|c| (c, ()))).into_iter().map(|(c, _)| c).collect()
}

fn forces_break(c: char) -> bool {
    matches!(CodePointMapData::<LineBreak>::new().get(c), LineBreak::MandatoryBreak | LineBreak::NextLine)
}

fn shown(text: &str, range: Range<usize>) -> Range<usize> {
    let mut part = &text[range.clone()];
    if let Some(c) = part.chars().next_back().filter(|c| forces_break(*c)) {
        part = &part[..part.len() - c.len_utf8()];
    }
    range.start..range.start + part.trim_end_matches(' ').len()
}

pub fn fill(text: &str, width: f32, anywhere: bool, mut measure: impl FnMut(Range<usize>) -> f32) -> Vec<Range<usize>> {
    let ends: Vec<usize> =
        LineSegmenter::new_dictionary(LineBreakOptions::default()).segment_str(text).filter(|&b| b > 0).collect();
    let mut lines = Vec::new();
    let (mut start, mut k) = (0, 0);
    while let Some(&first) = ends.get(k) {
        if anywhere
            && measure(shown(text, start..first)) > width
            && let Some(cut) = cut_at(text, start..first, width, &mut measure)
        {
            lines.push(start..cut);
            start = cut;
            continue;
        }
        let mut end = first;
        k += 1;
        while !text[start..end].chars().next_back().is_some_and(forces_break) {
            let Some(&next) = ends.get(k) else { break };
            if measure(shown(text, start..next)) > width {
                break;
            }
            end = next;
            k += 1;
        }
        lines.push(shown(text, start..end));
        start = end;
    }
    lines
}

fn cut_at(text: &str, range: Range<usize>, width: f32, measure: &mut impl FnMut(Range<usize>) -> f32) -> Option<usize> {
    let word = &text[range.clone()];
    let bounds: Vec<usize> = GraphemeClusterSegmenter::new()
        .segment_str(word)
        .filter(|&b| b > 0 && b < word.len())
        .map(|b| range.start + b)
        .collect();
    let first = *bounds.first()?;
    let (mut lo, mut hi) = (0, bounds.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if measure(range.start..bounds[mid]) <= width {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    Some(if lo == 0 { first } else { bounds[lo - 1] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by_chars(text: &str, width: f32) -> Vec<&str> {
        fill(text, width, false, |r| text[r].chars().count() as f32).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn white_space_collapses_as_normal_collapses_it() {
        assert_eq!(collapse_str("  a \t\n b  c "), "a b c ");
        assert_eq!(collapse_str(""), "");
        let owned = collapse([('a', 0), (' ', 0), (' ', 1), ('b', 1)]);
        assert_eq!(owned, vec![('a', 0), (' ', 0), ('b', 1)]);
    }

    #[test]
    fn a_word_that_fits_but_for_its_space_stays() {
        assert_eq!(by_chars("abc def ghi", 7.0), ["abc def", "ghi"]);
        assert_eq!(by_chars("abc def ghi", 6.0), ["abc", "def", "ghi"]);
    }

    #[test]
    fn a_word_wider_than_the_line_overflows_it() {
        assert_eq!(by_chars("abcdefgh ij", 4.0), ["abcdefgh", "ij"]);
    }

    fn anywhere(text: &str, width: f32) -> Vec<&str> {
        fill(text, width, true, |r| text[r].chars().count() as f32).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn anywhere_breaks_only_a_word_wider_than_its_line() {
        assert_eq!(anywhere("abcdefgh ij", 4.0), ["abcd", "efgh", "ij"]);
        assert_eq!(anywhere("abc def ghi", 7.0), ["abc def", "ghi"]);
        assert_eq!(anywhere("e\u{301}e\u{301}e\u{301}", 3.0), ["e\u{301}", "e\u{301}", "e\u{301}"]);
        assert_eq!(anywhere("abc", 0.0), ["a", "b", "c"]);
        assert_eq!(anywhere("ab cdefgh", 4.0), ["ab", "cdef", "gh"]);
    }

    #[test]
    fn a_forced_break_ends_its_line_and_is_not_shown() {
        assert_eq!(by_chars("ab\u{2028}cd", 10.0), ["ab", "cd"]);
    }

    #[test]
    fn the_opportunities_are_uax_14s() {
        assert_eq!(by_chars("well-known", 6.0), ["well-", "known"]);
        assert_eq!(by_chars("v0.4.4 x", 5.0), ["v0.4.4", "x"]);
    }

    #[test]
    fn empty_text_has_no_lines() {
        assert!(by_chars("", 10.0).is_empty());
    }
}
