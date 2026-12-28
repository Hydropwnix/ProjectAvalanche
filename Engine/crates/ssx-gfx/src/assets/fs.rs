//! Where the movies and images come from: the files of one tree by archive-relative path ([`FileSource`]), sources
//! over each other ([`Layered`]), the paths a movie names folded within their root. The game's sources over the
//! extracted archives and the packages' movies are `ssx_ui::sources` (the data folder's content registry).

use std::any::Any;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Result, bail};

use crate::image::ImageData;

/// The front end's root inside an archive; movie paths (and their import URLs) are relative to it.
pub const FE_ROOT: &str = "data/common/fe/";

/// Read access to the game's files by archive-relative path (`data/common/fe/views/hud.gfx`).
pub trait FileSource: Send + Sync {
    fn read(&self, path: &str) -> Option<Vec<u8>>;
    fn exists(&self, path: &str) -> bool;
    /// Every file below `dir` with `extension` (any case), as paths of this source: sorted, each once.
    fn list(&self, dir: &str, extension: &str) -> Vec<String>;
    /// An image file a movie names (an `.xpr` or `.dds` below `data/common/`), decoded.
    fn image(&self, path: &str) -> Result<ImageData>;
    /// The size of the picture a package puts in place of the image at `path`, when one does.
    fn replaced_size(&self, _path: &str) -> Option<(u32, u32)> {
        None
    }
    /// Whether `path` names an image of the content registry with no file of its own (a package's texture by its
    /// front-end path, `content.md` §17.6): loaded as an image where a movie is asked for.
    fn is_content_image(&self, _path: &str) -> bool {
        false
    }
    /// The data folder's content registry, when this source reads a data folder (packages' movies, strings, fonts).
    fn content(&self) -> Option<Arc<dyn UiContent>> {
        None
    }
    /// The package whose movie this source serves at `path` (`content.md` §18.2), when one does.
    fn package_origin(&self, _path: &str) -> Option<PackageOrigin> {
        None
    }
    /// A package's movie in place of the port's built view at `key` (`views/ava_hub.gfx`: `ava:ui/views/ava_hub`).
    fn port_override(&self, _key: &str) -> Option<(Vec<u8>, PackageOrigin)> {
        None
    }
}

/// What the player asks of the data folder's content registry (the game's `ssx_assets::content::GameContent`, behind
/// its sources: `ssx_ui::sources`, which recovers its own handle by its type through [`Any`]). The registry's inputs to
/// a decoded image (`super::ahead`), the strings a disc movie names (an added movie's calls, `avm1::calls`) and the
/// packages' fonts (`Library::apply_package_fonts`).
pub trait UiContent: Any + Send + Sync {
    /// The registry's count of changes.
    fn generation(&self) -> u64;
    /// The mounted packages' folders in the game's mount order, head first (`ssx_rules::data_roots::overlays`).
    fn overlays(&self) -> Vec<PathBuf>;
    /// The one mounted title update's folder (`ssx_rules::data_roots::title_update`).
    fn title_update(&self) -> Option<PathBuf>;
    /// The names a disc movie's ActionScript holds (its constant pools and pushed strings), by the movie's `ui` id;
    /// `None` for no disc movie of that id.
    fn disc_movie_strings(&self, id: &ssx_content::ContentId) -> Option<Arc<BTreeSet<String>>>;
    /// The packages' fonts, strongest package first (`content.md` §28).
    fn package_fonts(&self) -> Vec<PackageFont>;
}

/// A package's font as the library takes it: its id, its glyphs converted with its file, and the disc library's font it
/// replaces (`None`: a font the package adds).
pub struct PackageFont {
    pub id: ssx_content::ContentId,
    pub font: Arc<ssx_content::font::Converted>,
    pub replaces: Option<LibraryFont>,
}

/// A font of one region's font library (`gfxfontlib/<region>/gfxfontlib.gfx`), by its name there.
pub struct LibraryFont {
    pub region: String,
    pub name: String,
}

/// Where a package's movie came from: its `ui` id and the package (for the sandbox's log and its stop).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageOrigin {
    pub id: ssx_content::ContentId,
    pub source: String,
}

/// Sources over each other (`Docs/architecture/modding.md` §2.3): a path is read from the first layer that has it,
/// listings are merged, the last layer is the base (an image no layer above holds is the base's to resolve: the disc's
/// goes through the content registry by its texture id).
pub struct Layered {
    layers: Vec<Box<dyn FileSource>>,
}

impl Layered {
    /// `layers` from the top down; the last is the base.
    pub fn new(layers: Vec<Box<dyn FileSource>>) -> Result<Self> {
        if layers.is_empty() {
            bail!("a layered source needs a base");
        }
        Ok(Layered { layers })
    }
}

impl FileSource for Layered {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.layers.iter().find_map(|l| l.read(path))
    }

    fn exists(&self, path: &str) -> bool {
        self.layers.iter().any(|l| l.exists(path))
    }

    fn list(&self, dir: &str, extension: &str) -> Vec<String> {
        let all: std::collections::BTreeSet<String> = self.layers.iter().flat_map(|l| l.list(dir, extension)).collect();
        all.into_iter().collect()
    }

    fn image(&self, path: &str) -> Result<ImageData> {
        let (top, base) = self.layers.split_at(self.layers.len() - 1);
        match top.iter().find(|l| l.exists(path)) {
            Some(l) => l.image(path),
            None => base[0].image(path),
        }
    }

    fn replaced_size(&self, path: &str) -> Option<(u32, u32)> {
        let (top, base) = self.layers.split_at(self.layers.len() - 1);
        top.iter().find(|l| l.exists(path)).unwrap_or(&base[0]).replaced_size(path)
    }

    fn is_content_image(&self, path: &str) -> bool {
        self.layers.iter().any(|l| l.is_content_image(path))
    }

    fn content(&self) -> Option<Arc<dyn UiContent>> {
        self.layers.iter().find_map(|l| l.content())
    }

    fn package_origin(&self, path: &str) -> Option<PackageOrigin> {
        self.layers.iter().find_map(|l| l.package_origin(path))
    }

    fn port_override(&self, key: &str) -> Option<(Vec<u8>, PackageOrigin)> {
        self.layers.iter().find_map(|l| l.port_override(key))
    }
}

/// [`normalise`]d, `.` and `..` folded within the path; `None` when it climbs above its root or a segment holds a `:`
/// or a NUL (a drive or a stream on Windows): what a file source may join to its folder.
pub fn contained(rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    let n = normalise(rel);
    for seg in n.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s if s.contains([':', '\0']) => return None,
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// Forward slashes, lower case, no leading `./` or `/`.
pub fn normalise(rel: &str) -> String {
    let s = rel.replace('\\', "/").to_lowercase();
    s.trim_start_matches("./").trim_start_matches('/').to_string()
}

/// Joins a movie-relative URL to the movie's directory and folds `.` / `..` segments.
pub fn join(dir: &str, url: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    let url = url.replace('\\', "/");
    for seg in url.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_relative_urls() {
        assert_eq!(join("views/hud", "../components/HUD/x.swf"), "views/components/HUD/x.swf");
        assert_eq!(join("", "components/a.swf"), "components/a.swf");
        assert_eq!(normalise("Data\\Common\\FE\\x.GFX"), "data/common/fe/x.gfx");
    }

    /// A movie's URL is hostile: `..` folds within the path, a climb out of the root, a drive or a NUL is refused.
    #[test]
    fn paths_stay_inside_their_root() {
        assert_eq!(
            contained("data/common/fe/views/../components/a.gfx").as_deref(),
            Some("data/common/fe/components/a.gfx")
        );
        assert_eq!(contained("./data//x.gfx").as_deref(), Some("data/x.gfx"));
        for bad in ["../../etc/passwd", "data/../../x", "c:/windows/x", "data/a:b", "data/x\0y", "/../x"] {
            assert_eq!(contained(bad), None, "{bad}");
        }
    }
}
