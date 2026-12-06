use std::fmt;

macro_rules! enumerated {
    ($(#[$meta:meta])* $name:ident, { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$($name::$variant),+];
            pub const NAMES: &'static [&'static str] = &[$($text),+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }

            pub fn from_name(s: &str) -> Option<Self> {
                match s {
                    $($text => Some($name::$variant),)+
                    _ => None,
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

enumerated!(
ProjectType,
{
    Mod => "mod",
    Map => "map",
    Gamemode => "gamemode",
    Script => "script",
    Library => "library",
}
);

enumerated!(
Contains,
{
    Riders => "riders",
    Boards => "boards",
    Gear => "gear",
    Textures => "textures",
    Props => "props",
    Animations => "animations",
    Tricks => "tricks",
    Maps => "maps",
    Gamemodes => "gamemodes",
    Events => "events",
    Tuning => "tuning",
    Skies => "skies",
    Postfx => "postfx",
    Particles => "particles",
    Sounds => "sounds",
    Music => "music",
    Movies => "movies",
    Menus => "menus",
    Fonts => "fonts",
    Translations => "translations",
    Markers => "markers",
    Scripts => "scripts",
}
);

enumerated!(
Need,
{
    ClientScripts => "client-scripts",
    ShaderCode => "shader-code",
    Actionscript => "actionscript",
}
);

enumerated!(
Online,
{
    Looks => "looks",
    Ride => "ride",
}
);

enumerated!(
Category,
{
    Cosmetic => "cosmetic",
    Overhaul => "overhaul",
    QualityOfLife => "quality-of-life",
    Realism => "realism",
    Fun => "fun",
    Competitive => "competitive",
    Soundtrack => "soundtrack",
    Translation => "translation",
    Accessibility => "accessibility",
    Utility => "utility",
}
);

enumerated!(
Channel,
{
    Release => "release",
    Beta => "beta",
}
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    pub file: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GalleryImage {
    pub image: Media,
    pub thumb: Media,
    pub caption: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub url: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requires {
    pub name: String,
    pub range: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Changes {
    pub replaces: u32,
    pub adds: u32,
    pub patches: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub with: String,
    pub warnings: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub version: String,
    pub channel: Channel,
    pub api: u32,
    pub date: String,
    pub asset: Asset,
    pub contains: Vec<Contains>,
    pub online: Online,
    pub needs: Vec<Need>,
    pub requires: Vec<Requires>,
    pub changes: Changes,
    pub checked: Checked,
    pub downloads: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    pub id: u64,
    pub full_name: String,
    pub default_branch: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub login: String,
    pub id: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Links {
    pub issues: Option<String>,
    pub discord: Option<String>,
    pub donate: Option<String>,
    pub wiki: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub kind: ProjectType,
    pub title: String,
    pub summary: String,
    pub description: String,
    pub authors: Vec<String>,
    pub repo: Repo,
    pub owner: Owner,
    pub categories: Vec<Category>,
    pub licence: Option<String>,
    pub downloads: u64,
    pub published: String,
    pub updated: String,
    pub icon: Option<Media>,
    pub gallery: Vec<GalleryImage>,
    pub links: Links,
    pub versions: Vec<Version>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extras {
    pub site: ExtraRef,
    pub refused: ExtraRef,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtraRef {
    pub file: String,
    pub sha256: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    pub generated: String,
    pub checker: String,
    pub projects: Vec<Project>,
    pub extras: Extras,
}

impl Index {
    pub fn project(&self, name: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.name == name)
    }
}

impl Project {
    pub fn newest(&self, channel: Channel) -> Option<&Version> {
        self.versions.iter().find(|v| v.channel == channel)
    }

    pub fn latest(&self) -> Option<&Version> {
        self.newest(Channel::Release).or_else(|| self.versions.first())
    }

    pub fn newer_beta(&self) -> Option<&Version> {
        let latest = self.latest()?;
        let newer = self.versions.iter().find(|v| v.channel == Channel::Beta && v.date > latest.date)?;
        (newer != latest).then_some(newer)
    }
}
