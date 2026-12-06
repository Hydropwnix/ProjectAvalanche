use ssx_content::manifest::line_col;
use toml::{Table, Value};

use super::{FORMAT, LIST_FILE, MAX_LIST_BYTES, MAX_PROFILES, ProfileId};

// PORT(choice): a profile's name is compared folded: U+00B5 MICRO SIGN as U+03BC GREEK SMALL LETTER MU, U+00AF MACRON
// as U+02C9 MODIFIER LETTER MACRON, then lower-cased. The fonts' evidence: in both font libraries
// (data/common/fe/gfxfontlib/na and jp, DefineFont2) both fonts (DIN Mittelschrift Std, DIN Engschrift Std) give each
// of these pairs the same shape record byte for byte and the same advance (Mittelschrift µ/μ 550, ¯/ˉ 245; Engschrift
// 398, 191); every pair of the rule's 224 characters rasterised at 48 px per em: these two differ by 0 pixels, the next
// closest by 10 (',' / '.', ':' / ';'), Engschrift's 'I' / 'l' by 12 with advances 209 / 190 (not folded: "Ian" and
// "lan" are two names). Over the rule's characters Unicode's case folding (CaseFolding.txt C+F) adds only µ to μ; NFKC
// also folds ¹ ² ³ ª º into 1 2 3 a o (drawn differently) and leaves ¯ and ˉ apart. Only the profile list compares
// names (the servers check a name by the rule and compare none); the console's profiles were the dashboard's gamertags,
// and the game compares no names.
const DRAWN_AS: [(char, char); 2] = [('\u{00B5}', '\u{03BC}'), ('\u{00AF}', '\u{02C9}')];

pub(super) fn same_name(a: &str, b: &str) -> bool {
    a.chars().flat_map(folded).eq(b.chars().flat_map(folded))
}

fn folded(c: char) -> std::char::ToLowercase {
    DRAWN_AS.iter().find(|&&(drawn, _)| drawn == c).map_or(c, |&(_, read)| read).to_lowercase()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: ProfileId,
    pub name: Option<String>,
    extra: Table,
}

impl Entry {
    pub(crate) fn new(id: ProfileId, name: Option<String>) -> Self {
        Entry { id, name, extra: Table::new() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct List {
    pub active: ProfileId,
    pub profiles: Vec<Entry>,
    extra: Table,
}

const HEADER: &str =
    "# Project Avalanche's profiles: the launcher and the game write this file (Online, Profile & links).\n";

impl List {
    pub(crate) fn single(first: Entry) -> Self {
        List { active: first.id.clone(), profiles: vec![first], extra: Table::new() }
    }

    pub fn get(&self, id: &ProfileId) -> Option<&Entry> {
        self.profiles.iter().find(|e| &e.id == id)
    }

    pub fn active_entry(&self) -> Option<&Entry> {
        self.get(&self.active)
    }

    pub fn named_like(&self, name: &str, except: Option<&ProfileId>) -> Option<&Entry> {
        self.profiles
            .iter()
            .filter(|e| Some(&e.id) != except)
            .find(|e| e.name.as_deref().is_some_and(|n| same_name(n, name)))
    }

    pub fn parse(bytes: &[u8], file: &str) -> Result<Self, String> {
        if bytes.len() as u64 > MAX_LIST_BYTES {
            return Err(format!("{file}: larger than {MAX_LIST_BYTES} bytes"));
        }
        let text = std::str::from_utf8(bytes).map_err(|e| format!("{file}: not UTF-8: {e}"))?;
        let mut table: Table = toml::from_str(text).map_err(|e| {
            let (line, col) = e.span().map_or((0, 0), |s| line_col(text, s.start));
            format!("{file}:{line}:{col}: {}", ssx_core::text::message(e.message()))
        })?;
        let format = match table.remove("format") {
            Some(Value::Integer(f)) => f,
            Some(_) => return Err(format!("{file}: `format` is not a number")),
            None => return Err(format!("{file}: no `format` (not a profiles list)")),
        };
        if format != FORMAT {
            let newer = if format > FORMAT { " (a newer version of Project Avalanche wrote it)" } else { "" };
            return Err(format!("{file}: format {format}; this version reads format {FORMAT}{newer}"));
        }
        let active = match table.remove("active") {
            Some(Value::String(s)) => {
                ProfileId::parse(&s).ok_or_else(|| format!("{file}: `active` is no profile id: {}", quoted(&s)))?
            }
            Some(_) => return Err(format!("{file}: `active` is not a text")),
            None => return Err(format!("{file}: no `active` profile")),
        };
        let rows = match table.remove("profiles") {
            Some(Value::Array(rows)) => rows,
            Some(_) => return Err(format!("{file}: `profiles` is not a list of profiles")),
            None => return Err(format!("{file}: no `profiles`")),
        };
        if rows.len() > MAX_PROFILES {
            return Err(format!("{file}: {} profiles (at most {MAX_PROFILES})", rows.len()));
        }
        let mut profiles = Vec::with_capacity(rows.len());
        for (i, row) in rows.into_iter().enumerate() {
            let Value::Table(row) = row else { return Err(format!("{file}: profile {} is not a table", i + 1)) };
            profiles.push(entry(row, i + 1, file)?);
        }
        let list = List { active, profiles, extra: table };
        list.check().map_err(|why| format!("{file}: {why}"))?;
        Ok(list)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        let n = self.profiles.len();
        if n == 0 {
            return Err("the list holds no profile".into());
        }
        if n > MAX_PROFILES {
            return Err(format!("{n} profiles (at most {MAX_PROFILES})"));
        }
        for (i, e) in self.profiles.iter().enumerate() {
            if self.profiles[..i].iter().any(|o| o.id == e.id) {
                return Err(format!("the profile {} is listed twice", e.id));
            }
            if let Some(name) = &e.name {
                match ssx_core::name::player_name(name) {
                    Ok(n) if &n == name => {}
                    Ok(_) => return Err(format!("the name {} is not written as the rule writes it", quoted(name))),
                    Err(r) => return Err(format!("the name {}: {r}", quoted(name))),
                }
                if self.profiles[..i].iter().any(|o| o.name.as_deref().is_some_and(|m| same_name(m, name))) {
                    return Err(format!("two profiles are named {}", quoted(name)));
                }
            }
        }
        if self.get(&self.active).is_none() {
            return Err(format!("the active profile {} is not in the list", self.active));
        }
        Ok(())
    }

    pub fn to_toml(&self) -> String {
        let mut top = self.extra.clone();
        top.insert("format".into(), Value::Integer(FORMAT));
        top.insert("active".into(), Value::String(self.active.as_str().to_owned()));
        let rows = self
            .profiles
            .iter()
            .map(|e| {
                let mut row = e.extra.clone();
                row.insert("id".into(), Value::String(e.id.as_str().to_owned()));
                match &e.name {
                    Some(n) => row.insert("name".into(), Value::String(n.clone())),
                    None => row.remove("name"),
                };
                Value::Table(row)
            })
            .collect();
        top.insert("profiles".into(), Value::Array(rows));
        format!("{HEADER}{}", toml::to_string(&top).unwrap_or_default())
    }

    pub(crate) fn to_checked_bytes(&self) -> Result<Vec<u8>, String> {
        let text = self.to_toml();
        let back = Self::parse(text.as_bytes(), LIST_FILE)?;
        if back != *self {
            return Err("the list does not read back as written".into());
        }
        Ok(text.into_bytes())
    }
}

fn entry(mut row: Table, n: usize, file: &str) -> Result<Entry, String> {
    let id = match row.remove("id") {
        Some(Value::String(s)) => {
            ProfileId::parse(&s).ok_or_else(|| format!("{file}: profile {n}: {} is no profile id", quoted(&s)))?
        }
        Some(_) => return Err(format!("{file}: profile {n}: `id` is not a text")),
        None => return Err(format!("{file}: profile {n} has no `id`")),
    };
    let name = match row.remove("name") {
        Some(Value::String(s)) => Some(s),
        Some(_) => return Err(format!("{file}: profile {n}: `name` is not a text")),
        None => None,
    };
    Ok(Entry { id, name, extra: row })
}

fn quoted(s: &str) -> String {
    ssx_core::text::quoted_max(s, 64).to_string()
}
