use std::collections::BTreeSet;

use ssx_content::manifest::Declarations;

use super::remote::{Token, spans};
use super::{Finding, finding};
use crate::api::{API_LEVEL, Need, specs, specs_for};
use crate::host::Side;

fn declaration(need: Need) -> &'static str {
    match need {
        Need::Files => "`[permissions] files = [...]` (the kinds of the player's files it is given)",
        Need::Career => "`[permissions] career = true` (profile writes)",
        Need::Rules => "`[permissions] rules = true` (rule switches)",
        Need::Textures => "`[permissions] textures = true` (texture pixel reads)",
        Need::View => {
            "`[permissions] view = true` (view: it can show what the game keeps dark or hides in a whiteout; the \
             package's runs are marked as modded and servers may switch it off)"
        }
        Need::World => {
            "`[permissions] world = true` (its server scripts change the ride on single player's local host: riders \
             placed, frozen and dressed, the event restarted, the scene; the package's runs are marked as modded)"
        }
        Need::None | Need::Player => "no declaration",
    }
}

fn locals(toks: &[(usize, Token)]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let name = |k: usize| match toks.get(k).map(|t| &t.1) {
        Some(Token::Name(n)) => Some(n.clone()),
        _ => None,
    };
    for (k, (_, t)) in toks.iter().enumerate() {
        let Token::Name(word) = t else { continue };
        match word.as_str() {
            "local" => {
                if name(k + 1).as_deref() == Some("function") {
                    out.extend(name(k + 2));
                    continue;
                }
                let mut at = k + 1;
                while let Some(n) = name(at) {
                    out.insert(n);
                    if toks.get(at + 1).map(|t| &t.1) != Some(&Token::Punct(b',')) {
                        break;
                    }
                    at += 2;
                }
            }
            "function" => {
                let Some(open) = toks[k + 1..].iter().position(|t| t.1 == Token::Punct(b'(')).map(|p| k + 1 + p) else {
                    continue;
                };
                let mut depth = 0usize;
                for at in open..toks.len() {
                    match &toks[at].1 {
                        Token::Punct(b'(' | b'{' | b'[') => depth += 1,
                        Token::Punct(b')' | b'}' | b']') => {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                break;
                            }
                        }
                        Token::Name(n)
                            if depth == 1 && matches!(toks[at - 1].1, Token::Punct(b'(') | Token::Punct(b',')) =>
                        {
                            out.insert(n.clone());
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn assigned(source: &str, spanned: &[(usize, usize, Token)], k: usize) -> bool {
    let after = spanned[k].0
        + match &spanned[k].2 {
            Token::Name(n) => n.len(),
            _ => 0,
        };
    let rest = source.get(after..).unwrap_or_default().trim_start();
    rest.starts_with('=') && !rest.starts_with("==")
}

pub(super) fn globals<'a>(sources: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for source in sources {
        let spanned = spans(source);
        let tok = |k: usize| spanned.get(k).map(|t| &t.2);
        let name = |k: usize| match tok(k) {
            Some(Token::Name(n)) => Some(n.as_str()),
            _ => None,
        };
        let comma = |k: usize| tok(k) == Some(&Token::Punct(b','));
        let mut depth = 0usize;
        for k in 0..spanned.len() {
            match tok(k) {
                Some(Token::Punct(b'{')) => depth += 1,
                Some(Token::Punct(b'}')) => depth = depth.saturating_sub(1),
                _ => {}
            }
            let Some(n) = name(k) else { continue };
            let mut first = k;
            while first >= 2 && comma(first - 1) && name(first - 2).is_some() {
                first -= 2;
            }
            let mut last = k;
            while comma(last + 1) && name(last + 2).is_some() {
                last += 2;
            }
            let before = first.checked_sub(1).and_then(&tok);
            let defined = match before {
                Some(Token::Name(w)) if w == "function" => {
                    (k < 2 || name(k - 2) != Some("local")) && tok(k + 1) == Some(&Token::Punct(b'('))
                }
                Some(Token::Punct(b'.')) => k >= 2 && name(k - 2) == Some("_G") && assigned(source, &spanned, k),
                Some(Token::Punct(b':' | b'{' | b',')) => false,
                Some(Token::Name(w)) if w == "local" || w == "for" => false,
                _ => depth == 0 && assigned(source, &spanned, last),
            };
            if defined && n != "_G" {
                out.insert(n.to_string());
            }
        }
    }
    out
}

pub(super) fn check(
    path: &str,
    source: &str,
    api: u32,
    grants: &Declarations,
    defined: &BTreeSet<String>,
    out: &mut Vec<Finding>,
) {
    let has: BTreeSet<&str> = specs_for(Side::Client, api, grants).map(|s| s.name).collect();
    let absent: Vec<(&'static str, u32, Need)> = specs(Side::Client, API_LEVEL)
        .filter(|s| !matches!(s.needs, Need::None | Need::Player) && !has.contains(s.name))
        .map(|s| (s.name, s.api, s.needs))
        .collect();
    if absent.is_empty() {
        return;
    }
    let spanned = spans(source);
    let toks: Vec<(usize, Token)> = spanned.iter().map(|(_, line, t)| (*line, t.clone())).collect();
    let own = locals(&toks);
    let key = |k: usize| k > 0 && matches!(toks[k - 1].1, Token::Punct(b'{' | b',')) && assigned(source, &spanned, k);
    let is = |k: usize, word: &str| matches!(toks.get(k).map(|t| &t.1), Some(Token::Name(n)) if n == word);
    let dot = |k: usize| toks.get(k).map(|t| &t.1) == Some(&Token::Punct(b'.'));
    let mut seen = BTreeSet::new();
    for k in 0..toks.len() {
        if (k > 0 && matches!(toks[k - 1].1, Token::Punct(b'.' | b':'))) || key(k) {
            continue;
        }
        let Token::Name(first) = &toks[k].1 else { continue };
        for &(name, level, need) in &absent {
            let (head, member) = match name.split_once('.') {
                Some((lib, m)) => (lib, Some(m)),
                None => (name, None),
            };
            if first != head || own.contains(head) || defined.contains(head) {
                continue;
            }
            let hit = match member {
                None => !dot(k + 1),
                Some(m) => dot(k + 1) && is(k + 2, m),
            };
            if hit && seen.insert((toks[k].0, name)) {
                let needs = if level > api {
                    format!("API level {level} (`api = {level}` under `[resource]`) with {}", declaration(need))
                } else {
                    declaration(need).to_string()
                };
                let message = format!(
                    "{name} needs {needs}: without it the package's scripts do not have it (it reads nil and a call \
                     fails when it runs)"
                );
                out.push(finding("error", path, toks[k].0, message));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(src: &str, api: u32, grants: &Declarations) -> Vec<(usize, String)> {
        lines_with(src, api, grants, &BTreeSet::new())
    }

    fn lines_with(src: &str, api: u32, grants: &Declarations, defined: &BTreeSet<String>) -> Vec<(usize, String)> {
        let mut out = Vec::new();
        check("client/main.luau", src, api, grants, defined, &mut out);
        out.iter().map(|f| (f.line, f.message.to_string())).collect()
    }

    #[test]
    fn a_view_read_without_the_declaration_is_an_error_naming_it() {
        let src = "local y = getGroundHeight(1, 2)\n-- getGroundHeight(1, 2)\nlocal s = 'getGroundHeight(1, 2)'\n\
                   local f = getGroundHeight\nt.getGroundHeight(1)\nt:getGroundHeight(1)\n";
        let view = Declarations { view: true, ..Declarations::NONE };
        for (api, grants, needs) in [
            (1, &Declarations::NONE, "API level 2 (`api = 2` under `[resource]`) with `[permissions] view = true`"),
            (1, &view, "API level 2 (`api = 2` under `[resource]`) with `[permissions] view = true`"),
            (2, &Declarations::NONE, "`[permissions] view = true`"),
        ] {
            let got = lines(src, api, grants);
            assert_eq!(got.iter().map(|(l, _)| *l).collect::<Vec<_>>(), [1, 4], "level {api}: {got:?}");
            assert!(got[0].1.starts_with(&format!("getGroundHeight needs {needs}")), "level {api}: {got:?}");
        }
        assert!(lines(src, 2, &view).is_empty());
        let shadowed = "local function getGroundHeight(x, z) return 0 end\nprint(getGroundHeight(1, 2))\n";
        assert!(lines(shadowed, 1, &Declarations::NONE).is_empty());
        let param = "local function f(getGroundHeight) return getGroundHeight(1, 2) end\n";
        assert!(lines(param, 1, &Declarations::NONE).is_empty());
        let keys = "local t = { getGroundHeight = 1, x = 2 }\nlocal u = { 1, getGroundHeight = 2 }\n";
        assert!(lines(keys, 1, &Declarations::NONE).is_empty());
        assert_eq!(lines("if getGroundHeight == nil then end\n", 1, &Declarations::NONE).len(), 1);
        let markers = "local m = createMarker('ava:marker/gate', p)\nsetMarkerPosition(m, p)\nsetMarkerColor(m, 0)\n";
        let got = lines(markers, 1, &Declarations::NONE);
        let names: Vec<&str> = got.iter().map(|(_, m)| m.split_once(' ').map_or("", |(n, _)| n)).collect();
        assert_eq!(names, ["createMarker", "setMarkerPosition"], "{got:?}");
        let own: BTreeSet<String> = ["getGroundHeight".to_string()].into();
        assert!(lines_with(src, 1, &Declarations::NONE, &own).is_empty());
    }

    #[test]
    fn library_members_behind_a_declaration_are_found() {
        let src = "local p = place.light({})\nlocal q = place.objectLook({})\ncareer.setCredits(5)\n\
                   local c = career.getProfile()\n";
        let got = lines(src, 2, &Declarations::NONE);
        let found: Vec<(usize, &str)> =
            got.iter().map(|(l, m)| (*l, m.split_once(' ').map_or("", |(n, _)| n))).collect();
        assert_eq!(found, [(1, "place.light"), (3, "career.setCredits")], "{got:?}");
        assert!(got[1].1.contains("`[permissions] career = true`"), "{got:?}");
        assert!(lines("local place = {}\nplace.light({})\n", 2, &Declarations::NONE).is_empty());
        let got = lines("place.light({})\n", 1, &Declarations::NONE);
        assert!(got.len() == 1 && got[0].1.starts_with("place.light needs API level 2"), "{got:?}");
    }

    #[test]
    fn the_packages_own_globals_are_its_definitions() {
        let a = "function a() end\nb = 1\nlocal c = 1\nlocal function d() end\nx, e = 1, 2\n_G.f = 1\nt.g = 1\n";
        let b = "local t = { h = 1, k = 2 }\nfor i = 1, 2 do end\nlocal j, l = 1, 2\nfunction t.m() end\n\
                 if q == 1 then end\nprint(r, s)\n";
        let got: Vec<String> = globals([a, b].into_iter()).into_iter().collect();
        assert_eq!(got, ["a", "b", "e", "f", "x"]);
    }
}
