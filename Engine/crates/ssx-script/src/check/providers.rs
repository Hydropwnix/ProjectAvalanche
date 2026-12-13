use std::collections::BTreeMap;

use ssx_content::manifest::{MANIFEST_FILE, Manifest};
use ssx_content::ui::flow::script::{bare_name, is_bare};

use super::Finding;
use super::remote::{Token, spans};

pub(super) struct Registration {
    pub(super) line: usize,
    pub(super) column: usize,
    pub(super) name: Option<String>,
}

pub(super) fn registrations(src: &str) -> Vec<Registration> {
    let toks = spans(src);
    let mut out = Vec::new();
    for k in 0..toks.len() {
        let (off, line) = (toks[k].0, toks[k].1);
        let is = |i: usize, t: &Token| toks.get(i).is_some_and(|x| x.2 == *t);
        if !is(k, &Token::Name("ui".into()))
            || !is(k + 1, &Token::Punct(b'.'))
            || !is(k + 2, &Token::Name("provider".into()))
            || (k > 0 && matches!(toks[k - 1].2, Token::Punct(b'.' | b':')))
        {
            continue;
        }
        let literal = |i: usize| match toks.get(i).map(|t| &t.2) {
            Some(Token::Text(Some(t))) => Some(t.clone()),
            _ => None,
        };
        let name = match toks.get(k + 3).map(|t| &t.2) {
            Some(Token::Punct(b'(')) if matches!(toks.get(k + 5).map(|t| &t.2), Some(Token::Punct(b',' | b')'))) => {
                literal(k + 4)
            }
            Some(Token::Text(_)) => literal(k + 3),
            _ => None,
        };
        let line_start = src[..off].rfind('\n').map_or(0, |n| n + 1);
        out.push(Registration { line, column: src[line_start..off].chars().count() + 1, name });
    }
    out
}

fn error(severity: &'static str, file: &str, (line, column): (usize, usize), message: String) -> Finding {
    Finding { severity, file: file.to_string(), line, column, message: ssx_core::text::Text::from(message) }
}

pub(super) fn check(m: &Manifest, found: &[(String, Registration)], out: &mut Vec<Finding>) {
    let ns = m.resource.name.as_str();
    let own: BTreeMap<&str, (usize, usize)> = m
        .positions
        .entries
        .iter()
        .filter(|(id, _)| id.namespace() == ns)
        .filter_map(|(id, at)| bare_name(id).map(|n| (n, *at)))
        .collect();
    let mut computed = false;
    for (path, r) in found {
        let at = (r.line, r.column);
        match &r.name {
            None => {
                computed = true;
                let why = "ui.provider of a computed name: its data definition is checked when it runs";
                out.push(error("note", path, at, why.into()));
            }
            Some(n) if !is_bare(n) => out.push(error(
                "error",
                path,
                at,
                format!(
                    "ui.provider: {n:?} is no provider's bare name ([A-Za-z0-9_]; the game names it `{ns}:<name>`)"
                ),
            )),
            Some(n) if !own.contains_key(n.as_str()) => out.push(error(
                "error",
                path,
                at,
                format!(
                    "ui.provider: the package has no data definition {ns}:ui/viewmodels/datadefinitions/{n}: refused"
                ),
            )),
            Some(_) => {}
        }
    }
    for (n, at) in &own {
        if found.iter().any(|(_, r)| r.name.as_deref() == Some(*n)) {
            continue;
        }
        let id = format!("{ns}:ui/viewmodels/datadefinitions/{n}");
        if computed {
            let why = format!("{id}: no client script registers it by a literal ui.provider(\"{n}\", …)");
            out.push(error("warning", MANIFEST_FILE, *at, why));
        } else {
            let why = format!(
                "{id}: no client script registers this provider (ui.provider(\"{n}\", …)): its data objects would \
                 never be served and its actions refused"
            );
            out.push(error("error", MANIFEST_FILE, *at, why));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(src: &str) -> Vec<(usize, usize, Option<String>)> {
        registrations(src).into_iter().map(|r| (r.line, r.column, r.name)).collect()
    }

    #[test]
    fn registrations_are_found_with_their_place() {
        let src = "ui.provider(\"store\", {})\n  ui.provider('menu')\n-- ui.provider('no')\nlocal s = \"ui.provider('no')\"\n\
                   x.ui.provider('no')\nui.provider(name, {})\nlocal f = ui.provider\nui.provider 'bare'\n\
                   ui.provider('a' .. 'b')\n";
        assert_eq!(
            names(src),
            [
                (1, 1, Some("store".into())),
                (2, 3, Some("menu".into())),
                (6, 1, None),
                (7, 11, None),
                (8, 1, Some("bare".into())),
                (9, 1, None),
            ]
        );
    }
}
