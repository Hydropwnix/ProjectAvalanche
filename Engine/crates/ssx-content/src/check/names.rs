use std::collections::BTreeMap;

use crate::id::ContentId;
use crate::manifest::MANIFEST_FILE;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Entry,
    Patch,
    Part,
    Pattern,
    Rule,
}

impl Role {
    pub fn word(self) -> &'static str {
        match self {
            Role::Entry => "entry",
            Role::Patch => "patch",
            Role::Part => "part",
            Role::Pattern => "pattern",
            Role::Rule => "rule",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Naming {
    pub role: Role,
    pub kind: &'static str,
    pub id: Option<ContentId>,
    pub part_of: Option<ContentId>,
    pub by: String,
    pub at: (usize, usize),
}

pub const MANIFEST: &str = "manifest";
pub const TEXTURE_SETTINGS: &str = "texture-settings";
pub const STRING_TABLE: &str = "string-table";
pub const DOCUMENT: &str = "document";
pub const DEFINITIONS: &str = "definitions";
pub const INDEX: &str = "index";

impl Naming {
    pub fn entry(id: &ContentId, at: (usize, usize)) -> Self {
        Naming::by_manifest(Role::Entry, id.kind().as_str(), Some(id.clone()), at)
    }

    pub fn patch(id: &ContentId, at: (usize, usize)) -> Self {
        Naming::by_manifest(Role::Patch, id.kind().as_str(), Some(id.clone()), at)
    }

    pub fn pattern(section: &'static str, at: (usize, usize)) -> Self {
        Naming::by_manifest(Role::Pattern, section, None, at)
    }

    pub fn part(owner: &ContentId, by: &str, at: (usize, usize)) -> Self {
        let kind = owner.kind().as_str();
        Naming { role: Role::Part, kind, id: None, part_of: Some(owner.clone()), by: by.to_string(), at }
    }

    pub fn part_of_none(kind: &'static str, by: &str, at: (usize, usize)) -> Self {
        Naming { role: Role::Part, kind, id: None, part_of: None, by: by.to_string(), at }
    }

    pub fn rule(kind: &'static str) -> Self {
        Naming { role: Role::Rule, kind, id: None, part_of: None, by: String::new(), at: (0, 0) }
    }

    fn by_manifest(role: Role, kind: &'static str, id: Option<ContentId>, at: (usize, usize)) -> Self {
        Naming { role, kind, id, part_of: None, by: MANIFEST_FILE.to_string(), at }
    }

    pub fn source(&self) -> String {
        match (self.role, self.at.0) {
            (Role::Rule, _) => "rule".to_string(),
            (_, 0) => self.by.clone(),
            (_, line) => format!("{}:{line}", self.by),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    by_file: BTreeMap<String, Vec<Naming>>,
}

impl Names {
    pub fn add(&mut self, file: impl Into<String>, naming: Naming) {
        let file = file.into();
        if naming.role == Role::Part && naming.by == file {
            return;
        }
        let namings = self.by_file.entry(file).or_default();
        if !namings.contains(&naming) {
            let at = namings.partition_point(|n| n.role <= naming.role);
            namings.insert(at, naming);
        }
    }

    pub fn contains(&self, file: &str) -> bool {
        self.by_file.contains_key(file)
    }

    pub fn of(&self, file: &str) -> &[Naming] {
        self.by_file.get(file).map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_namings_keep_the_strongest_first_once_each() {
        let id: ContentId = "pack:anim/clip".parse().unwrap();
        let mut n = Names::default();
        n.add("anims/clip.gltf", Naming::pattern("files.include", (9, 1)));
        n.add("anims/clip.gltf", Naming::part(&id, "anims/clip.toml", (1, 1)));
        n.add("anims/clip.gltf", Naming::entry(&id, (6, 1)));
        n.add("anims/clip.gltf", Naming::entry(&id, (6, 1)));
        n.add("anims/clip.toml", Naming::part(&id, "anims/clip.toml", (0, 0)));
        let roles: Vec<Role> = n.of("anims/clip.gltf").iter().map(|x| x.role).collect();
        assert_eq!(roles, [Role::Entry, Role::Part, Role::Pattern]);
        assert!(!n.contains("anims/clip.toml") && n.of("anims/clip.toml").is_empty());
        let sources: Vec<String> = n.of("anims/clip.gltf").iter().map(Naming::source).collect();
        assert_eq!(sources, ["resource.toml:6", "anims/clip.toml:1", "resource.toml:9"]);
        assert_eq!(Naming::part(&id, "anims/clip.toml", (0, 0)).source(), "anims/clip.toml");
        assert_eq!(Naming::rule(MANIFEST).source(), "rule");
        assert_eq!((Naming::entry(&id, (6, 1)).kind, Naming::part(&id, "x", (0, 0)).part_of), ("anim", Some(id)));
    }
}
