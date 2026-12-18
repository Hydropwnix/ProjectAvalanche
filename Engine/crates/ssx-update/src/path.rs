use std::fmt;
use std::path::{Path, PathBuf};

use crate::types::Platform;

pub const MAX_PATH: usize = 120;
const MAX_PARTS: usize = 4;
const MAX_PART: usize = 64;

const APP: &str = "app";

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FilePath(String);

impl FilePath {
    pub fn parse(text: &str, platform: Platform) -> Result<Self, &'static str> {
        let parts: Vec<&str> = text.split('/').collect();
        if text.len() > MAX_PATH || parts.len() > MAX_PARTS {
            return Err("more than 120 characters or 4 parts");
        }
        parts.iter().try_for_each(|part| name(part))?;
        if text != platform.launcher() && (parts.len() < 2 || parts[0] != APP) {
            return Err("neither the launcher nor below app/");
        }
        Ok(Self(text.to_owned()))
    }

    pub fn parse_flat(text: &str, platform: Platform) -> Option<Self> {
        flat(platform).map(|(path, _)| path).find(|path| path.0 == text)
    }

    pub fn launcher(platform: Platform) -> Self {
        Self(platform.launcher().to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn key(&self) -> String {
        self.0.to_ascii_lowercase()
    }

    pub fn folders(&self) -> impl Iterator<Item = &str> {
        self.0.match_indices('/').map(|(at, _)| &self.0[..at])
    }

    pub fn under(&self, root: &Path) -> PathBuf {
        below(root, &self.0)
    }
}

const FLAT: [(&str, bool); 19] = [
    ("avalanche-game", true),
    ("avalanche-movie", true),
    ("avalanche-server", true),
    ("ssx-assets", true),
    ("ssx-script-check", true),
    ("ssx-map-check", true),
    ("ssx-shader-check", true),
    ("THIRD_PARTY_NOTICES.txt", false),
    ("THIRD_PARTY_NOTICES-server.txt", false),
    ("THIRD_PARTY_NOTICES-tools.txt", false),
    ("README.txt", false),
    ("fonts/NotoSans-Regular.ttf", false),
    ("fonts/NotoSansArabic-Regular.ttf", false),
    ("fonts/NotoSansHebrew-Regular.ttf", false),
    ("fonts/NotoSansDevanagari-Regular.ttf", false),
    ("fonts/NotoSansThai-Regular.ttf", false),
    ("fonts/NotoSansCJKjp-Regular.otf", false),
    ("fonts/OFL.txt", false),
    ("fonts/fonts.toml", false),
];

pub fn flat(platform: Platform) -> impl Iterator<Item = (FilePath, bool)> {
    let ending = if platform == Platform::WindowsX64 { ".exe" } else { "" };
    let path = move |name, program| FilePath(format!("{name}{}", if program { ending } else { "" }));
    FLAT.into_iter().map(move |(name, program)| (path(name, program), program))
}

pub(crate) fn below(root: &Path, path: &str) -> PathBuf {
    path.split('/').fold(root.to_path_buf(), |at, part| at.join(part))
}

impl fmt::Display for FilePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for FilePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

fn name(part: &str) -> Result<(), &'static str> {
    let allowed = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b' ' | b'.' | b'_' | b'+' | b'-');
    if part.is_empty() || part.len() > MAX_PART || !part.bytes().all(allowed) {
        return Err("a part that is not 1 to 64 of the characters A-Z a-z 0-9 space . _ + -");
    }
    if !part.as_bytes()[0].is_ascii_alphanumeric() || part.ends_with([' ', '.']) {
        return Err("a part that does not begin with a letter or digit, or ends with a space or a dot");
    }
    let stem = part.split('.').next().unwrap_or(part).trim_end_matches(' ').to_ascii_uppercase();
    let port = |port: &str| stem.strip_prefix(port).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || port("COM") || port("LPT") {
        return Err("a name Windows keeps for a device");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) const HOSTILE: [&str; 44] = [
        "",
        "/",
        "app",
        "app/",
        "/app/a",
        "app//a",
        "app/./a",
        "app/../a",
        "../a",
        "..",
        "app/..",
        "app/a/..",
        "app\\a",
        "app/..\\a",
        "app/a\\b",
        "C:/a",
        "C:a",
        "app/C:a",
        "app/a:stream",
        "\\\\server\\a",
        "//server/a",
        "App/a",
        "update/lock",
        "update/../app/a",
        "install.json",
        "portable.txt",
        "Project Avalanche.exe/a",
        "project-avalanche2",
        "app/con",
        "app/CON.txt",
        "app/nul .txt",
        "app/Aux.tar.gz",
        "app/com0",
        "app/LPT9.x",
        "app/prn/a",
        "app/a.",
        "app/a ",
        "app/a /b",
        "app/.hidden",
        "app/-rf",
        "app/\u{e4}",
        "app/a\0",
        "app/a\nb",
        "app/1/2/3/4",
    ];

    #[test]
    fn a_path_is_a_file_of_the_build() {
        for platform in Platform::ALL {
            for good in [
                "app/avalanche-game.exe",
                "app/fonts/Noto Sans.ttf",
                "app/a/b/c",
                "app/com",
                "app/com10",
                "app/console.txt",
                "app/lpt",
                "app/nulls",
                "app/0+_-.x",
                "app/app",
                "app/update/lock",
                platform.launcher(),
            ] {
                assert_eq!(FilePath::parse(good, platform).map(|p| p.0).as_deref(), Ok(good));
            }
            for bad in HOSTILE {
                assert!(FilePath::parse(bad, platform).is_err(), "{bad:?}");
            }
        }
        assert!(FilePath::parse("project-avalanche", Platform::WindowsX64).is_err());
        assert!(FilePath::parse("app/CONIN$", Platform::WindowsX64).is_err());
        let long = |n: usize| format!("app/{}/{}", "a".repeat(64), "b".repeat(n));
        assert!(FilePath::parse(&long(51), Platform::LinuxX64).is_ok());
        assert!(FilePath::parse(&long(52), Platform::LinuxX64).is_err());
        assert!(FilePath::parse(&format!("app/{}", "a".repeat(65)), Platform::LinuxX64).is_err());
    }

    #[test]
    fn the_flat_names_are_a_fixed_table() {
        let windows: Vec<_> = flat(Platform::WindowsX64).map(|(p, _)| p.0).collect();
        assert!(windows.contains(&"avalanche-game.exe".into()) && windows.contains(&"fonts/OFL.txt".into()));
        assert!(FilePath::parse_flat("avalanche-game", Platform::LinuxX64).is_some());
        for other in ["avalanche-game.exe", "fonts", "fonts/../a", "recomplauncher.json", "portable.txt", "README.TXT"]
        {
            assert_eq!(FilePath::parse_flat(other, Platform::LinuxX64), None, "{other}");
        }
    }

    #[test]
    fn a_path_knows_its_folders() {
        let path = FilePath::parse("app/Fonts/a.ttf", Platform::LinuxX64).unwrap();
        assert_eq!(path.folders().collect::<Vec<_>>(), ["app", "app/Fonts"]);
        assert_eq!(path.key(), "app/fonts/a.ttf");
        assert_eq!(path.under(Path::new("/x")), Path::new("/x/app/Fonts/a.ttf"));
    }
}
