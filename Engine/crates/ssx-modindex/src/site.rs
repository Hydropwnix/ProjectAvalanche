use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::json;
pub use super::json::Error;
use crate::types::Index;

pub const MAX_SITE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_README_BYTES: usize = 200_000;
pub const MAX_NOTES_BYTES: usize = 40_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectText {
    pub readme: Option<String>,
    pub notes: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Site {
    pub projects: BTreeMap<String, ProjectText>,
}

impl Site {
    pub fn get(&self, name: &str) -> Option<&ProjectText> {
        self.projects.get(name)
    }
}

impl Index {
    pub fn names(&self) -> BTreeSet<String> {
        self.projects.iter().map(|p| p.name.clone()).collect()
    }
}

pub fn read_site(bytes: &[u8], names: &BTreeSet<String>) -> Result<Site, Error> {
    if bytes.len() as u64 > MAX_SITE_BYTES {
        return json::fail("site", format!("larger than {MAX_SITE_BYTES} bytes"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Error::at("site", "not UTF-8 text"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value: Value = serde_json::from_str(text)
        .map_err(|e| Error::at("site", format!("not JSON: {}", ssx_core::text::Text::new(e))))?;
    site_from_value(&value, names)
}

pub fn site_from_value(value: &Value, names: &BTreeSet<String>) -> Result<Site, Error> {
    let o = json::object(value, "site", &["format", "projects"], &[])?;
    if json::int(&o["format"], "site.format", 0, json::MAX_SAFE_INTEGER)? != 1 {
        return json::fail("site.format", "this site reads format 1 only");
    }
    let Value::Object(projects) = &o["projects"] else {
        return json::fail("site.projects", "expected an object");
    };
    let mut out = BTreeMap::new();
    for (name, v) in projects {
        if !names.contains(name) {
            return json::fail("site.projects", format!("unknown key {}", ssx_core::text::quoted(name)));
        }
        let path = format!("site.projects.{name}");
        let p = json::object(v, &path, &["readme", "notes"], &[])?;
        let Value::Object(notes) = &p["notes"] else {
            return json::fail(&format!("{path}.notes"), "expected an object");
        };
        let mut read = BTreeMap::new();
        for (version, md) in notes {
            let at = format!("{path}.notes.{version}");
            json::semver(&Value::String(version.clone()), &at)?;
            read.insert(version.clone(), json::text(md, &at, MAX_NOTES_BYTES)?);
        }
        let readme = match &p["readme"] {
            Value::Null => None,
            v => Some(json::text(v, &format!("{path}.readme"), MAX_README_BYTES)?),
        };
        out.insert(name.clone(), ProjectText { readme, notes: read });
    }
    Ok(Site { projects: out })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn names() -> BTreeSet<String> {
        ["neon-board".to_string(), "neon-core".to_string()].into()
    }

    fn good() -> Value {
        json!({
            "format": 1,
            "projects": {
                "neon-board": {
                    "readme": "# Neon board\n\nA board.",
                    "notes": { "1.2.0": "- Brighter edges", "1.0.0": "First release." }
                },
                "neon-core": { "readme": null, "notes": {} }
            }
        })
    }

    fn refused(v: &Value, names: &BTreeSet<String>) -> Error {
        site_from_value(v, names).expect_err("refused")
    }

    #[test]
    fn a_site_json_is_read() {
        let site = site_from_value(&good(), &names()).expect("accepted");
        let board = site.get("neon-board").expect("its text");
        assert_eq!(board.readme.as_deref(), Some("# Neon board\n\nA board."));
        assert_eq!(board.notes.len(), 2);
        assert_eq!(board.notes["1.0.0"], "First release.");
        assert_eq!(site.get("neon-core").map(|p| p.readme.clone()), Some(None));
        assert_eq!(site.get("neon-core").map(|p| p.notes.len()), Some(0));
        assert!(site.get("other").is_none());
    }

    #[test]
    fn every_rule_of_the_site_reader_is_refused_with_its_path() {
        type Change = (&'static str, &'static str, fn(&mut Value));
        let cases: &[Change] = &[
            ("not an object", "site", |v| *v = json!([])),
            ("an unknown root key", "site", |v| v["extra"] = json!(1)),
            ("a missing root key", "site", |v| _ = v.as_object_mut().unwrap().remove("projects")),
            ("another format", "site.format", |v| v["format"] = json!(2)),
            ("format not a number", "site.format", |v| v["format"] = json!("1")),
            ("projects not an object", "site.projects", |v| v["projects"] = json!([])),
            ("a project the index does not list", "site.projects", |v| {
                v["projects"]["other"] = json!({"readme": null, "notes": {}})
            }),
            ("a project not an object", "site.projects.neon-board", |v| v["projects"]["neon-board"] = json!("x")),
            ("an unknown key in a project", "site.projects.neon-board", |v| {
                v["projects"]["neon-board"]["extra"] = json!(1)
            }),
            ("a missing project key", "site.projects.neon-board", |v| {
                _ = v["projects"]["neon-board"].as_object_mut().unwrap().remove("notes")
            }),
            ("notes not an object", "site.projects.neon-board.notes", |v| {
                v["projects"]["neon-board"]["notes"] = json!([])
            }),
            ("a version key that is not a version", "site.projects.neon-board.notes.1.2", |v| {
                v["projects"]["neon-board"]["notes"]["1.2"] = json!("x")
            }),
            ("a note that is not text", "site.projects.neon-board.notes.1.2.0", |v| {
                v["projects"]["neon-board"]["notes"]["1.2.0"] = json!(1)
            }),
            ("a note with a control character", "site.projects.neon-board.notes.1.2.0", |v| {
                v["projects"]["neon-board"]["notes"]["1.2.0"] = json!("a\u{7}b")
            }),
            ("a readme that is not text", "site.projects.neon-board.readme", |v| {
                v["projects"]["neon-board"]["readme"] = json!(1)
            }),
            ("a readme with a carriage return", "site.projects.neon-board.readme", |v| {
                v["projects"]["neon-board"]["readme"] = json!("a\rb")
            }),
            ("a readme with a bidi override", "site.projects.neon-board.readme", |v| {
                v["projects"]["neon-board"]["readme"] = json!("a\u{202e}b")
            }),
        ];
        for (why, path, change) in cases {
            let mut v = good();
            change(&mut v);
            let e = refused(&v, &names());
            assert_eq!(e.path(), *path, "{why}: {e}");
        }
    }

    #[test]
    fn the_site_limits_are_read_at_their_bounds() {
        let mut v = good();
        v["projects"]["neon-board"]["readme"] = json!("x".repeat(MAX_README_BYTES));
        v["projects"]["neon-board"]["notes"]["1.2.0"] = json!("y".repeat(MAX_NOTES_BYTES));
        site_from_value(&v, &names()).expect("at the bounds");
        v["projects"]["neon-board"]["readme"] = json!("x".repeat(MAX_README_BYTES + 1));
        assert!(site_from_value(&v, &names()).is_err_and(|e| e.path() == "site.projects.neon-board.readme"));
        let mut v = good();
        v["projects"]["neon-board"]["notes"]["1.2.0"] = json!("y".repeat(MAX_NOTES_BYTES + 1));
        assert!(site_from_value(&v, &names()).is_err_and(|e| e.reason().contains("longer than")));
        let mut v = good();
        v["projects"]["neon-board"]["readme"] = json!("a\tb\nc");
        site_from_value(&v, &names()).expect("tabs and line breaks");
        let mut bytes = vec![0xef, 0xbb, 0xbf];
        bytes.extend(serde_json::to_vec(&good()).unwrap());
        read_site(&bytes, &names()).expect("a byte order mark is taken off");
        assert!(read_site(&vec![b'{'; MAX_SITE_BYTES as usize + 1], &names()).is_err());
        assert!(read_site(b"not json", &names()).is_err());
    }
}
