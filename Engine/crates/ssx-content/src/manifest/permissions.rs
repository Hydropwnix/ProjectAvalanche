use std::collections::BTreeSet;

use serde::Deserialize;
use toml::Spanned;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileKind {
    Image,
    Audio,
    Movie,
}

impl FileKind {
    pub const ALL: [FileKind; 3] = [FileKind::Image, FileKind::Audio, FileKind::Movie];

    pub fn name(self) -> &'static str {
        match self {
            FileKind::Image => "image",
            FileKind::Audio => "audio",
            FileKind::Movie => "movie",
        }
    }

    fn shown(self) -> &'static str {
        match self {
            FileKind::Image => "pictures",
            FileKind::Audio => "songs and sounds",
            FileKind::Movie => "movies",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Permissions {
    pub request: Vec<String>,
    pub files: Vec<FileKind>,
    pub career: bool,
    pub rules: bool,
    pub textures: bool,
    pub view: bool,
    pub world: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Declarations {
    pub files: BTreeSet<FileKind>,
    pub career: bool,
    pub rules: bool,
    pub textures: bool,
    pub view: bool,
    pub world: bool,
}

impl Declarations {
    pub const NONE: Declarations = Declarations {
        files: BTreeSet::new(),
        career: false,
        rules: false,
        textures: false,
        view: false,
        world: false,
    };

    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && !self.career && !self.rules && !self.textures && !self.view && !self.world
    }

    pub fn key(&self) -> String {
        let mut parts = Vec::new();
        if !self.files.is_empty() {
            let kinds: Vec<&str> = self.files.iter().map(|k| k.name()).collect();
            parts.push(format!("files={}", kinds.join("+")));
        }
        if self.career {
            parts.push("career".into());
        }
        if self.rules {
            parts.push("rules".into());
        }
        if self.textures {
            parts.push("textures".into());
        }
        if self.view {
            parts.push("view".into());
        }
        if self.world {
            parts.push("world".into());
        }
        if parts.is_empty() { "none".into() } else { parts.join(";") }
    }

    // PORT(choice): the wording the player is told (the user, 2026-11-30: "we definitely should notice the player
    // what the mod can do"; told, never asked); the console had no mods and so no such text.
    pub fn abilities(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.files.is_empty() {
            let kinds: Vec<&str> = self.files.iter().map(|k| k.shown()).collect();
            out.push(format!("uses {} you give it", list_words(&kinds)));
        }
        if self.career {
            out.push("can change your profile (credits, riders' XP and levels, items)".into());
        }
        if self.rules {
            out.push("can change the game's rules in single player (its runs are marked as modded)".into());
        }
        if self.textures {
            out.push("can read the pixels of the game's and other mods' textures".into());
        }
        if self.view {
            out.push(
                "can show what the game keeps dark or hidden in a whiteout: its own lights, effects, models and \
                 markers, the ground anywhere, riders the game does not show (its runs are marked as modded; servers \
                 may switch them off)"
                    .into(),
            );
        }
        if self.world {
            out.push(
                "can change the ride from its scripts in single player: place, freeze and dress riders, restart the \
                 event, change the light, the sky, the weather and the picture's colours (its runs are marked as modded)"
                    .into(),
            );
        }
        out
    }
}

impl Permissions {
    pub fn declarations(&self) -> Declarations {
        Declarations {
            files: self.files.iter().copied().collect(),
            career: self.career,
            rules: self.rules,
            textures: self.textures,
            view: self.view,
            world: self.world,
        }
    }
}

// PORT(choice): the default abilities named in the notice and on the Mods page (the coordinator, 2026-11-30: "menus,
// music, HUD drawing, run-time look changes"); the console had no mods.
pub const DEFAULT_ABILITIES: &str = "its own menus, music, sounds, drawing over the screen and changes to the look";

// PORT(choice): the level-1 defaults named in the notice and on the Mods page (level 1 has `playMusic`, `playSound`,
// `draw.*` and markers, no menus or look changes); the console had no mods.
pub const DEFAULT_ABILITIES_1: &str = "music, sounds and drawing over the screen";

impl super::Manifest {
    pub(crate) fn runs_on_client(&self) -> bool {
        !(self.scripts.client.is_empty() && self.scripts.shared.is_empty())
    }

    pub fn world_scripts(&self) -> bool {
        self.permissions.world && !(self.scripts.server.is_empty() && self.scripts.shared.is_empty())
    }

    // PORT(choice): the sentences the launcher's install, its Mods page and the game's main-menu notice show (the user,
    // 2026-11-30: "we definitely should notice the player what the mod can do"); the console had no mods.
    pub fn told(&self) -> Option<String> {
        let declared = self.permissions.declarations().abilities();
        let words: Vec<&str> = declared.iter().map(String::as_str).collect();
        if !self.runs_on_client() {
            return self.world_scripts().then(|| format!("It {}.", list_words(&words)));
        }
        let defaults = if self.resource.api >= 2 { DEFAULT_ABILITIES } else { DEFAULT_ABILITIES_1 };
        let mut s = format!("Without asking, it has {defaults}.");
        if !declared.is_empty() {
            s.push_str(&format!(" It also {}.", list_words(&words)));
        }
        Some(s)
    }

    pub fn told_key(&self) -> Option<String> {
        (self.runs_on_client() || self.world_scripts())
            .then(|| format!("api{}:{}", self.resource.api, self.permissions.declarations().key()))
    }
}

pub fn list_words(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_string(),
        [head @ .., last] => format!("{} and {last}", head.join(", ")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawPermissions {
    #[serde(default)]
    pub request: Vec<String>,
    pub files: Option<Spanned<Vec<Spanned<FileKind>>>>,
    pub career: Option<Spanned<bool>>,
    pub rules: Option<Spanned<bool>>,
    pub textures: Option<Spanned<bool>>,
    pub view: Option<Spanned<bool>>,
    pub world: Option<Spanned<bool>>,
}
