//! The game's file sources over the data folder (split from the player's `fs` when the player became `ssx-gfx`, pull
//! request #184): the extracted archives mounted over one tree, as the game mounts them (`bootcache`, `fecache`,
//! `memresident`, … all hold `data/common/fe/`), and the packages' movies, both with the data folder's content registry
//! (`ssx_assets::content::GameContent`) as the player's [`UiContent`].

use std::any::Any;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use ssx_assets::content::GameContent;
use ssx_gfx::fs::{FE_ROOT, FileSource, LibraryFont, PackageFont, PackageOrigin, UiContent, contained, normalise};
use ssx_gfx::image::ImageData;

/// The data folder's content registry as the player asks for it.
struct ContentHandle(Arc<GameContent>);

impl UiContent for ContentHandle {
    fn generation(&self) -> u64 {
        self.0.generation()
    }

    fn overlays(&self) -> Vec<PathBuf> {
        ssx_assets::data_roots::overlays()
    }

    fn title_update(&self) -> Option<PathBuf> {
        ssx_assets::data_roots::title_update()
    }

    fn disc_movie_strings(&self, id: &ssx_content::ContentId) -> Option<Arc<BTreeSet<String>>> {
        self.0.disc_movie_strings(id)
    }

    fn package_fonts(&self) -> Vec<PackageFont> {
        self.0
            .package_fonts()
            .into_iter()
            .map(|f| PackageFont {
                id: f.id,
                font: f.font,
                replaces: f.replaces.map(|l| LibraryFont { region: l.region, name: l.name }),
            })
            .collect()
    }
}

/// `content` as the player's [`UiContent`].
fn handle(content: Arc<GameContent>) -> Arc<dyn UiContent> {
    Arc::new(ContentHandle(content))
}

/// The content registry behind `fs` (the game's sources: [`Disc`], [`PackageMovies`]), when it reads a data folder.
pub fn content_of(fs: &dyn FileSource) -> Option<Arc<GameContent>> {
    let content = fs.content()?;
    let any: &dyn Any = &*content;
    any.downcast_ref::<ContentHandle>().map(|h| h.0.clone())
}

/// The packages' movies by their `ui` ids (`content.md` §18.2): a disc movie's path serves the strongest package's
/// movie that parses within the movie caps (`GameContent::package_movie`), a package's added movie is served at
/// `data/common/fe/mods/<ns>/<path>.gfx`, the port's built views' keys at `ava:ui/…`. Mounted over the port's files and
/// the disc only when a package provides movies.
pub struct PackageMovies {
    content: Arc<GameContent>,
}

impl PackageMovies {
    pub fn new(content: Arc<GameContent>) -> Self {
        PackageMovies { content }
    }

    fn movie(&self, path: &str, port: bool) -> Option<ssx_assets::content::m6::PackageMovie> {
        let id = ssx_content::ui::movie_id(&normalise(path), port)?;
        if self.is_flow_file(&id) {
            return None;
        }
        self.content.package_movie(&id)
    }

    /// A flow file's id (`content.md` §18.14) is no movie: its popups', view models', data definitions' and nav's ids
    /// never, a package's view's when the strongest package's file there is a layout (built by the port's view
    /// builder, `game::port::flow`), so neither is passed over as a broken movie.
    fn is_flow_file(&self, id: &ssx_content::ContentId) -> bool {
        use ssx_content::ui::flow::{Flow, is_json};
        match Flow::of(id) {
            None => false,
            Some(Flow::View) => self.content.with_registry(|r| {
                r.providers(id).next().is_some_and(|(m, src)| {
                    m.layer > ssx_content::Layer::Port
                        && matches!(src.load(id), Ok(ssx_content::Asset::Bytes(b)) if is_json(&b))
                })
            }),
            Some(_) => true,
        }
    }
}

impl FileSource for PackageMovies {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.movie(path, false).map(|m| m.bytes.to_vec())
    }

    fn exists(&self, path: &str) -> bool {
        self.movie(path, false).is_some()
    }

    fn list(&self, _dir: &str, _extension: &str) -> Vec<String> {
        Vec::new()
    }

    fn image(&self, path: &str) -> Result<ImageData> {
        bail!("{path}: a package's images are textures (the disc's source resolves them by id)")
    }

    fn content(&self) -> Option<Arc<dyn UiContent>> {
        Some(handle(self.content.clone()))
    }

    fn package_origin(&self, path: &str) -> Option<PackageOrigin> {
        let id = ssx_content::ui::movie_id(&normalise(path), false)?;
        if self.is_flow_file(&id) {
            return None;
        }
        self.content.package_movie(&id).map(|m| PackageOrigin { id, source: m.source })
    }

    fn port_override(&self, key: &str) -> Option<(Vec<u8>, PackageOrigin)> {
        let path = format!("{FE_ROOT}{key}");
        let id = ssx_content::ui::movie_id(&path, true)?;
        if self.is_flow_file(&id) {
            return None;
        }
        self.content.package_movie(&id).map(|m| (m.bytes.to_vec(), PackageOrigin { id, source: m.source }))
    }
}

/// `Game-Data/Extracted/big`: one directory per archive, searched in name order; images through the data folder's
/// content registry (`ssx_assets::content::GameContent`: the disc's, or a mod's).
pub struct Disc {
    archives: Vec<PathBuf>,
    root: PathBuf,
}

impl Disc {
    pub fn new(root: &Path) -> Result<Self> {
        let mut archives: Vec<PathBuf> = std::fs::read_dir(root)
            .with_context(|| format!("reading {}", root.display()))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        archives.sort();
        Ok(Disc { archives, root: root.to_path_buf() })
    }

    /// The file for `rel` (backslashes and case normalised: the extracted names are lower case; `.` and `..` folded,
    /// a path that climbs out of the archives or names a drive is no file: a movie's URL is hostile input). The mounted
    /// packages come first in the game's mount order (`content.md` §3.1), their member layout then the decode root,
    /// then the title update's copy, then the disc's archives (`ssx_assets::data_roots`, one chain for every path
    /// loader).
    pub fn find(&self, rel: &str) -> Option<PathBuf> {
        let rel = contained(rel)?;
        ssx_assets::data_roots::find(&self.root, &rel)
    }

    /// Every file below `dir` (archive-relative), de-duplicated across archives, the mounted packages and the title
    /// update, sorted.
    pub fn list(&self, dir: &str, extension: &str) -> Vec<String> {
        let Some(dir) = contained(dir) else { return Vec::new() };
        let mut out = std::collections::BTreeSet::new();
        let mut roots: Vec<PathBuf> = ssx_assets::data_roots::title_update().into_iter().collect();
        roots.extend(ssx_assets::content::dlc::active_roots());
        for root in roots {
            for prefix in [root.clone(), root.join("bootcache")] {
                walk(&prefix.join(&dir), &mut |p| {
                    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension))
                        && let Ok(rel) = p.strip_prefix(&prefix)
                    {
                        out.insert(rel.to_string_lossy().replace('\\', "/"));
                    }
                });
            }
        }
        for a in &self.archives {
            walk(&a.join(&dir), &mut |p| {
                if p.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension))
                    && let Ok(rel) = p.strip_prefix(a)
                {
                    out.insert(rel.to_string_lossy().replace('\\', "/"));
                }
            });
        }
        out.into_iter().collect()
    }
}

fn walk(dir: &Path, f: &mut dyn FnMut(&Path)) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, f);
        } else {
            f(&p);
        }
    }
}

impl FileSource for Disc {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.find(path)?).ok()
    }

    fn exists(&self, path: &str) -> bool {
        self.find(path).is_some() || self.is_content_image(path) || is_dev_peak_image(path)
    }

    fn content(&self) -> Option<Arc<dyn UiContent>> {
        Some(handle(GameContent::of(&self.root)))
    }

    fn is_content_image(&self, path: &str) -> bool {
        // (the test peak's picture is drawn, not read: the menus load it as an image, not a movie file)
        if is_dev_peak_image(path) {
            return true;
        }
        ssx_assets::content::textures::ui_image_id(&normalise(path))
            .is_some_and(|id| ssx_assets::content::GameContent::of(&self.root).has(&id))
    }

    fn list(&self, dir: &str, extension: &str) -> Vec<String> {
        Disc::list(self, dir, extension)
    }

    fn replaced_size(&self, path: &str) -> Option<(u32, u32)> {
        let id = ssx_assets::content::textures::common_texture_id(&normalise(path))?;
        let content = ssx_assets::content::GameContent::of(&self.root);
        if content.winner_layer(&id)? == ssx_content::Layer::Base {
            return None;
        }
        let found = content.base_texture(&id, &ssx_content::texture::Want::PLANE).ok()?;
        found.texture.levels.first().map(|l| (l.width, l.height))
    }

    /// The image `path` names by its texture id (`data/common/fe/x.dds` → `ssx:texture/fe/x`): the game's file —
    /// the `.xpr` beside a `.dds` of the same name wins, as the game's image creator opens it — or a mod's.
    fn image(&self, path: &str) -> Result<ImageData> {
        let full = normalise(path);
        if is_dev_peak_image(path) {
            return Ok(dev_peak_image(path));
        }
        if !(full.ends_with(".xpr") || full.ends_with(".dds")) {
            bail!("{path}: no reader for this image type");
        }
        // a package's texture by its front-end path, else the disc's by its own
        let id = ssx_assets::content::textures::ui_image_id(&full)
            .or_else(|| ssx_assets::content::textures::common_texture_id(&full));
        let content = ssx_assets::content::GameContent::of(&self.root);
        if let Some(retro) = retro_portrait(&full)
            && content.has(&retro)
            && let Ok(found) = content.texture(&retro, &ssx_content::texture::Want::PLANE)
            && let Some(level) = found.texture.levels.into_iter().next()
            && let Some(rgba) = level.images.into_iter().next()
        {
            return Ok(ImageData { width: level.width, height: level.height, rgba, source: path.to_string() });
        }
        // a render recipe's texture is drawn: rendered for the next draw (`content.md` §33.4), whichever file this one is
        if let Some(id) = &id {
            content.recipe_wanted(id);
        }
        // a DLC's or the title update's own file (the update's `headtohead_icon.dds`) is decoded as the game's image
        // creator opens it, unless a package above the base content provides the image's id (its `[override]`, a
        // run-time override): the registry's layers decide that, as for every other texture
        let overlay = || ssx_assets::data_roots::overlay_only(&full);
        if let Some(file) = overlay_file(id.as_ref().and_then(|id| content.winner_layer(id)), overlay) {
            let texture = ssx_assets::content::textures::decode_path(&file)
                .with_context(|| format!("decoding {} ({path})", file.display()))?;
            let level = texture.levels.into_iter().next().with_context(|| format!("{path}: no level"))?;
            return Ok(ImageData {
                width: level.width,
                height: level.height,
                rgba: level.images.into_iter().next().with_context(|| format!("{path}: no image"))?,
                source: path.to_string(),
            });
        }
        let id = id.with_context(|| format!("{path}: not a texture id"))?;
        let found =
            content.texture(&id, &ssx_content::texture::Want::PLANE).with_context(|| format!("decoding {path}"))?;
        let level = found.texture.levels.into_iter().next().with_context(|| format!("{path}: no level"))?;
        let (width, height) = (level.width, level.height);
        let rgba = level.images.into_iter().next().with_context(|| format!("{path}: no image"))?;
        Ok(ImageData { width, height, rgba, source: path.to_string() })
    }
}

/// The Enhanced Menus game update: the retro riders' portraits (the DLC's `dlc<rider>` pictures) from the
/// enhanced-menus mod's own, which v0.4.3's packages can't replace by id (the base game has no ids for the DLC's
/// pictures). A full portrait of its own for the card (`locked/`) and every suit's bottom half (`pants/`), and a blank
/// over it for every suit's top half (`jacket/`); none while the mod (its `texture/retro/...`) isn't mounted.
fn retro_portrait(path: &str) -> Option<ssx_content::ContentId> {
    let lower = path.to_ascii_lowercase();
    let at = lower.find("riderportraitslarge/")? + "riderportraitslarge/".len();
    let (folder, file) = lower[at..].split_once('/')?;
    let stem = file.strip_suffix(".dds").or_else(|| file.strip_suffix(".xpr")).unwrap_or(file);
    let rider = stem.split('_').next()?;
    if !rider.starts_with("dlc") || rider.len() <= 3 || !rider.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let name = match folder {
        "locked" | "pants" => rider,
        "jacket" => "blank",
        _ => return None,
    };
    format!("enhanced-menus:texture/retro/{name}").parse().ok()
}

/// The DLC's or title update's file a front-end image is decoded from (`overlay`), unless the id's winner (`winner`, its
/// layer) lies above the base content: a package's override wins over the base content's files whichever base source
/// holds them (`Docs/architecture/content.md` §3.1, the layers; round modgap1's defect D1).
fn overlay_file(winner: Option<ssx_content::Layer>, overlay: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    if winner.is_some_and(|layer| layer > ssx_content::Layer::Base) {
        return None;
    }
    overlay()
}

fn is_dev_peak_image(path: &str) -> bool {
    // (asked for by the menus with their folder in front: `data/common/fe/assets/peak/…`)
    normalise(path).ends_with(ssx_assets::content::data::dev_peak::IMAGE)
}

/// A port mod: the test peak's picture, drawn here (no file has it): "{ }" in white on black, the developers' sign.
fn dev_peak_image(path: &str) -> ImageData {
    const W: u32 = 512;
    const H: u32 = 288;
    const HALF: f32 = 9.0;
    // (the left brace as quadratic curves (start, control, end); the right one is it mirrored. The peak box shows the
    // picture stretched taller than it is and cut off at the bottom: its middle as shown is about 131.5 px down, not
    // 144, so the braces are centred there)
    const LEFT: [[(f32, f32); 3]; 6] = [
        [(218.0, 71.5), (190.0, 71.5), (190.0, 97.5)],
        [(190.0, 97.5), (190.0, 106.5), (190.0, 115.5)],
        [(190.0, 115.5), (190.0, 131.5), (164.0, 131.5)],
        [(164.0, 131.5), (190.0, 131.5), (190.0, 147.5)],
        [(190.0, 147.5), (190.0, 156.5), (190.0, 165.5)],
        [(190.0, 165.5), (190.0, 191.5), (218.0, 191.5)],
    ];
    let mirror = |q: [(f32, f32); 3]| q.map(|(x, y)| (W as f32 - x, y));
    let mut strokes: Vec<((f32, f32), (f32, f32))> = Vec::new();
    for q in LEFT.into_iter().chain(LEFT.map(mirror)) {
        let at = |t: f32| {
            let (u, [a, b, c]) = (1.0 - t, q);
            (u * u * a.0 + 2.0 * u * t * b.0 + t * t * c.0, u * u * a.1 + 2.0 * u * t * b.1 + t * t * c.1)
        };
        for i in 0..12 {
            strokes.push((at(i as f32 / 12.0), at((i + 1) as f32 / 12.0)));
        }
    }
    let distance = |p: (f32, f32), (a, b): ((f32, f32), (f32, f32))| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-9)).clamp(0.0, 1.0);
        ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
    };
    let mut rgba = Vec::with_capacity((W * H * 4) as usize);
    for y in 0..H {
        for x in 0..W {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let d = strokes.iter().map(|&s| distance(p, s)).fold(f32::MAX, f32::min);
            let v = ((HALF + 0.5 - d).clamp(0.0, 1.0) * 255.0) as u8;
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    ImageData { width: W, height: H, rgba, source: path.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DLC's or the title update's file decodes a front-end image unless a package above the base content provides
    /// its id (D1: a package's picture lost to a DLC's file of that path).
    #[test]
    fn a_package_above_the_base_wins_over_an_overlay_file() {
        use ssx_content::Layer;
        let file = || Some(PathBuf::from("dlc/data/common/fe/x.dds"));
        assert_eq!(overlay_file(Some(Layer::ClientMods), file), None);
        assert_eq!(overlay_file(Some(Layer::Server), file), None);
        assert_eq!(overlay_file(Some(Layer::Port), file), None);
        assert_eq!(overlay_file(Some(Layer::Base), file), file());
        assert_eq!(overlay_file(None, file), file());
        assert_eq!(overlay_file(Some(Layer::Base), || None), None);
    }

    /// A 4 × 4 DXT1 `.dds` of one colour (RGB565 `colour`, every texel colour 0).
    fn dds_dxt1(colour: u16) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(b"DDS ");
        let mut header = [0u32; 31];
        header[0] = 124; // size
        header[1] = 0x1 | 0x2 | 0x4 | 0x1000 | 0x80000; // caps, height, width, pixel format, linear size
        header[2] = 4; // height
        header[3] = 4; // width
        header[4] = 8; // linear size
        header[6] = 1; // levels
        header[18] = 32; // the pixel format's size
        header[19] = 0x4; // a four-cc
        header[20] = u32::from_le_bytes(*b"DXT1");
        header[26] = 0x1000; // caps: a texture
        for v in header {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.extend_from_slice(&colour.to_le_bytes());
        d.extend_from_slice(&0u16.to_le_bytes());
        d.extend_from_slice(&[0; 4]);
        d
    }

    fn png_rgba(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        let mut writer = e.write_header().expect("a PNG header");
        writer.write_image_data(&rgba.repeat((w * h) as usize)).expect("the PNG's pixels");
        drop(writer);
        out
    }

    /// The whole path: a DLC overlay's `fe/d1pic.dds` (red) and a mounted package's `[override]` of its id
    /// `ssx:texture/fe/d1pic` (a blue PNG): the front end's image is the package's; without the package, the DLC's.
    #[test]
    fn disc_image_takes_a_packages_override_over_a_dlc_file() {
        let base = std::env::temp_dir().join(format!("ssx-ui-d1-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (big, dlc, pkg) = (base.join("big"), base.join("dlc"), base.join("pkg"));
        for dir in [big.join("data0"), dlc.join("data/common/fe"), pkg.clone()] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(dlc.join("data/common/fe/d1pic.dds"), dds_dxt1(0xf800)).unwrap();
        std::fs::write(
            pkg.join("resource.toml"),
            "[resource]\nname = \"d1-test\"\nversion = \"1.0.0\"\napi = 1\n[override]\n\"ssx:texture/fe/d1pic\" = \"pic.png\"\n",
        )
        .unwrap();
        std::fs::write(pkg.join("pic.png"), png_rgba(4, 4, [0, 0, 255, 255])).unwrap();
        ssx_assets::data_roots::set_overlays(vec![dlc.clone()]);
        let disc = Disc::new(&big).unwrap();
        let before = disc.image("data/common/fe/d1pic.dds").unwrap();
        assert_eq!(&before.rgba[..4], &[255, 0, 0, 255], "the DLC's file without a package");
        let content = ssx_assets::content::GameContent::of(&big);
        let source = ssx_content::package::PackageSource::open(&pkg).unwrap();
        let id: ssx_content::ContentId = "ssx:texture/fe/d1pic".parse().unwrap();
        content.swap_dev_package(None, source, [id].into());
        let after = disc.image("data/common/fe/d1pic.dds").unwrap();
        assert_eq!((after.width, after.height), (4, 4));
        assert_eq!(&after.rgba[..4], &[0, 0, 255, 255], "the package's override over the DLC's file");
        ssx_assets::data_roots::set_overlays(Vec::new());
        let _ = std::fs::remove_dir_all(&base);
    }
}
