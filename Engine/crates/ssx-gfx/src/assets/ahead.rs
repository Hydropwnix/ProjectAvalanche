//! Images the library decodes ahead of their first load, on a thread of its own ([`super::library::Library`]'s
//! `decode_ahead`; `Docs/architecture/performance.md` §39), and movies it parses ahead with their imports and images
//! (`parse_ahead`, §42).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use ssx_formats::gfx::{Movie, Tag};

use super::library::{icon_file, icon_finer, movie_key, sharpen_button_icon};
use crate::fs::{FE_ROOT, FileSource};
use crate::image::{self, ImageData};

/// Files one request decodes ahead at most (the notifications' icons are 178).
pub const MAX_FILES: usize = 1024;

/// What decides which file a path reads and how it decodes, besides the source's own layers: the mounted packages'
/// and the title update's folders (`ssx_rules::data_roots`) and the content registry's count of changes, both as the
/// source's content registry gives them ([`crate::fs::UiContent`]). An image decoded under other inputs is not handed
/// out.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Inputs {
    overlays: Vec<PathBuf>,
    title_update: Option<PathBuf>,
    content: Option<u64>,
}

impl Inputs {
    fn now(fs: &dyn FileSource) -> Self {
        match fs.content() {
            Some(c) => Inputs { overlays: c.overlays(), title_update: c.title_update(), content: Some(c.generation()) },
            // a source without the content registry reads no data folder: no folder decides its files
            None => Inputs { overlays: Vec::new(), title_update: None, content: None },
        }
    }
}

/// The images one thread decodes, by archive-relative file (`data/common/fe/…`, as `Library::load_movie` names it).
pub struct Ahead {
    inputs: Inputs,
    images: Arc<Mutex<HashMap<String, ImageData>>>,
}

/// Whether `data` starts with a movie's signature (CFX, GFX, FWS, CWS): a file that does is parsed as a movie,
/// anything else is loaded as an image.
pub fn is_movie(data: &[u8]) -> bool {
    matches!(data.get(..3), Some(b"CFX" | b"GFX" | b"FWS" | b"CWS"))
}

/// `file` decoded as `Library::load_movie` would load it, when that is an image: a content image, or a file
/// without a movie's signature. `None` for a movie, a missing file and an image that does not decode (the load
/// reports those itself).
fn decode(fs: &dyn FileSource, file: &str) -> Option<ImageData> {
    if !fs.is_content_image(file) && fs.read(file).is_none_or(|d| is_movie(&d)) {
        return None;
    }
    image::load(fs, file).ok()
}

/// What the menus' loads need, made ready on threads of its own (a port addition): a movie parsed, with the movies it
/// imports and its pictures, or a picture decoded (and made finer, if the menus draw it so). The menus' loads wait for
/// theirs in the queue (the console's load queue did too) and the frames go on meanwhile, where each held its frame
/// up till it was read, decoded and parsed.
pub struct Loader {
    inputs: Inputs,
    shared: Arc<Shared>,
    /// The loads asked for: when, and whether a menu waits for it (not only made ready beforehand).
    asked: HashMap<String, (std::time::Instant, bool)>,
}

#[derive(Default)]
struct Shared {
    work: Mutex<Work>,
    wake: std::sync::Condvar,
    found: Mutex<Found>,
}

#[derive(Default)]
struct Work {
    queue: std::collections::VecDeque<(String, HashSet<String>)>,
    done: HashSet<String>,
    closed: bool,
}

const LOADERS: usize = 3;
/// A load not made ready after this long is done on the game's thread after all.
const LOAD_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

impl Drop for Loader {
    fn drop(&mut self) {
        self.shared.work.lock().unwrap_or_else(PoisonError::into_inner).closed = true;
        self.shared.wake.notify_all();
    }
}

impl Loader {
    pub fn start(fs: &Arc<dyn FileSource>) -> std::io::Result<Self> {
        let loader = Loader { inputs: Inputs::now(fs.as_ref()), shared: Arc::default(), asked: HashMap::new() };
        for _ in 0..LOADERS {
            let (shared, fs) = (loader.shared.clone(), fs.clone());
            std::thread::Builder::new().name("ui loader".into()).spawn(move || {
                loop {
                    let mut w = shared.work.lock().unwrap_or_else(PoisonError::into_inner);
                    let (key, held) = loop {
                        if w.closed {
                            return;
                        }
                        if let Some(job) = w.queue.pop_front() {
                            break job;
                        }
                        w = shared.wake.wait(w).unwrap_or_else(PoisonError::into_inner);
                    };
                    drop(w);
                    let made = std::panic::AssertUnwindSafe(|| make_ready(fs.as_ref(), &key, held, &shared.found));
                    let _ = std::panic::catch_unwind(made);
                    shared.work.lock().unwrap_or_else(PoisonError::into_inner).done.insert(key);
                }
            })?;
        }
        Ok(loader)
    }

    pub fn is_current(&self, fs: &dyn FileSource) -> bool {
        self.inputs == Inputs::now(fs)
    }

    /// Whether a load is ready; asked for if it isn't yet. (`wanted`: a menu waits for it, before those made ready
    /// beforehand.)
    pub fn ready(&mut self, key: &str, wanted: bool, held: impl FnOnce() -> HashSet<String>) -> bool {
        let now = std::time::Instant::now();
        let mut w = self.shared.work.lock().unwrap_or_else(PoisonError::into_inner);
        if w.done.contains(key) {
            return true;
        }
        match self.asked.get_mut(key) {
            None => {
                let job = (key.to_string(), held());
                if wanted {
                    // (behind the others waited for, ahead of the rest)
                    let at = w.queue.iter().position(|(k, _)| self.asked.get(k).is_none_or(|a| !a.1));
                    let at = at.unwrap_or(w.queue.len());
                    w.queue.insert(at, job);
                } else {
                    w.queue.push_back(job);
                }
                self.asked.insert(key.to_string(), (now, wanted));
                self.shared.wake.notify_one();
                false
            }
            Some(a) if wanted && !a.1 => {
                *a = (now, true);
                if let Some(at) = w.queue.iter().position(|(k, _)| k == key)
                    && let Some(job) = w.queue.remove(at)
                {
                    w.queue.push_front(job);
                }
                false
            }
            Some(a) => a.0.elapsed() > LOAD_WAIT,
        }
    }

    pub fn take_movie(&self, file: &str) -> Option<Movie> {
        self.shared.found.lock().unwrap_or_else(PoisonError::into_inner).movies.remove(file)
    }

    pub fn take_image(&self, path: &str) -> Option<ImageData> {
        self.shared.found.lock().unwrap_or_else(PoisonError::into_inner).images.remove(path)
    }

    pub fn take_icon(&self, key: &str) -> Option<Icon> {
        self.shared.found.lock().unwrap_or_else(PoisonError::into_inner).icons.remove(key)
    }
}

/// An equipment icon made ready: its baked picture, or the game's and that made finer.
pub enum Icon {
    Baked(ssx_core::icon_studio::RenderedIcon),
    Game(ImageData, Option<(u64, ImageData)>),
}

fn make_ready(fs: &dyn FileSource, key: &str, held: HashSet<String>, out: &Mutex<Found>) {
    if !key.contains("equipmenticons/") {
        return walk_from(fs, key.to_string(), &mut Walk { seen: held, walked: 0 }, out);
    }
    let icon = match ssx_core::icon_studio::baked(&ssx_core::icon_studio::icon_name(key)) {
        Some(b) => Icon::Baked(b),
        None => {
            let Some(img) = decode(fs, &icon_file(key)) else { return };
            let finer = icon_finer(&img);
            Icon::Game(img, finer)
        }
    };
    out.lock().unwrap_or_else(PoisonError::into_inner).icons.insert(key.to_string(), icon);
}

impl Ahead {
    /// Decodes `files` (at most [`MAX_FILES`]) on a thread named `ui images ahead`, in order; `Err` when the OS
    /// gives no thread.
    pub fn start(fs: Arc<dyn FileSource>, mut files: Vec<String>) -> std::io::Result<Self> {
        files.truncate(MAX_FILES);
        let inputs = Inputs::now(fs.as_ref());
        let images = Arc::new(Mutex::new(HashMap::new()));
        let out = images.clone();
        std::thread::Builder::new().name("ui images ahead".into()).spawn(move || {
            for file in files {
                if let Some(img) = decode(fs.as_ref(), &file) {
                    out.lock().unwrap_or_else(PoisonError::into_inner).insert(file, img);
                }
            }
        })?;
        Ok(Ahead { inputs, images })
    }

    /// Whether the images were decoded under the inputs `fs` has now.
    pub fn is_current(&self, fs: &dyn FileSource) -> bool {
        self.inputs == Inputs::now(fs)
    }

    /// `file`'s image when the thread has decoded it, handed out once.
    pub fn take(&self, file: &str) -> Option<ImageData> {
        self.images.lock().unwrap_or_else(PoisonError::into_inner).remove(file)
    }
}

/// Movies one request parses ahead at most, with the movies they import (the HUD's view and its seven containers reach
/// 38 on the disc).
pub const MAX_MOVIES: usize = 64;

/// The movies (with the movies they import) and their external images one thread parses and decodes, by
/// archive-relative file, as `Library::load_movie` and its imports read them.
pub struct MoviesAhead {
    inputs: Inputs,
    found: Arc<Mutex<Found>>,
}

#[derive(Default)]
struct Found {
    movies: HashMap<String, Movie>,
    images: HashMap<String, ImageData>,
    icons: HashMap<String, Icon>,
}

impl MoviesAhead {
    /// Parses the movies of `keys` (below `data/common/fe/`, as `movie_key` names them) and every movie they import,
    /// at most [`MAX_MOVIES`], with their external images, on a thread named `ui movies ahead`; a file the load would
    /// take as an image is decoded as one. The movies of `held` (the library's, which a load takes from there) are
    /// neither parsed nor walked for their imports. `Err` when the OS gives no thread.
    pub fn start(fs: Arc<dyn FileSource>, keys: Vec<String>, held: HashSet<String>) -> std::io::Result<Self> {
        let inputs = Inputs::now(fs.as_ref());
        let found = Arc::new(Mutex::new(Found::default()));
        let out = found.clone();
        std::thread::Builder::new()
            .name("ui movies ahead".into())
            .spawn(move || walk(fs.as_ref(), keys, held, &out))?;
        Ok(MoviesAhead { inputs, found })
    }

    /// Whether the movies were parsed under the inputs `fs` has now.
    pub fn is_current(&self, fs: &dyn FileSource) -> bool {
        self.inputs == Inputs::now(fs)
    }

    pub fn has_movie(&self, file: &str) -> bool {
        let found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        found.movies.contains_key(file) || found.images.contains_key(file)
    }

    /// `file`'s movie when the thread has parsed it, handed out once.
    pub fn take_movie(&self, file: &str) -> Option<Movie> {
        self.found.lock().unwrap_or_else(PoisonError::into_inner).movies.remove(file)
    }

    /// The image file `path` when the thread has decoded it, handed out once.
    pub fn take_image(&self, path: &str) -> Option<ImageData> {
        self.found.lock().unwrap_or_else(PoisonError::into_inner).images.remove(path)
    }
}

/// The movies of `keys` in their order, each with its imports in the order a load reaches them (a movie, then its
/// imports by character id) before the next key's, each parsed once and none of `held`; an image a movie names
/// (`ExternalImage`, the file `image::resolve_external` finds) or a key that is an image decoded. A file that is
/// missing or does not parse is left to the load, which reports it.
fn walk(fs: &dyn FileSource, keys: Vec<String>, held: HashSet<String>, out: &Mutex<Found>) {
    let mut walk = Walk { seen: held, walked: 0 };
    for key in keys {
        walk_from(fs, key, &mut walk, out);
    }
}

/// What a [`walk`] has reached: the keys it does not walk (the library's movies and the ones it walked) and how many
/// it walked (at most [`MAX_MOVIES`]).
struct Walk {
    seen: HashSet<String>,
    walked: usize,
}

/// [`walk`] of one key and the movies it imports, past the ones `walk` has seen.
fn walk_from(fs: &dyn FileSource, key: String, walk: &mut Walk, out: &Mutex<Found>) {
    let mut queue = std::collections::VecDeque::from([key]);
    while let Some(key) = queue.pop_front() {
        if walk.walked >= MAX_MOVIES || !walk.seen.insert(key.clone()) {
            continue;
        }
        walk.walked += 1;
        let file = format!("{FE_ROOT}{key}");
        if let Some(img) = decode(fs, &file) {
            let img = sharpen_button_icon(img);
            out.lock().unwrap_or_else(PoisonError::into_inner).images.insert(file, img);
            continue;
        }
        let Some(data) = fs.read(&file) else { continue };
        let Ok(movie) = Movie::parse(&data) else { continue };
        let dir = file.rsplit_once('/').map_or(String::new(), |(d, _)| format!("{d}/"));
        let mut imports: Vec<(u16, String)> = Vec::new();
        for t in &movie.tags {
            match &t.tag {
                Tag::ExternalImage(e) => {
                    let Some(path) = image::resolve_external(fs, &dir, &e.file_name) else { continue };
                    if let Ok(img) = image::load(fs, &path) {
                        let img = sharpen_button_icon(img);
                        out.lock().unwrap_or_else(PoisonError::into_inner).images.entry(path).or_insert(img);
                    }
                }
                Tag::ImportAssets { url, assets, .. } => {
                    imports.extend(assets.iter().map(|(cid, _)| (*cid, url.clone())));
                }
                _ => {}
            }
        }
        out.lock().unwrap_or_else(PoisonError::into_inner).movies.insert(file, movie);
        imports.sort();
        queue.extend(imports.into_iter().map(|(_, url)| movie_key(&url)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{Result, bail};

    /// A movie at `a.gfx`, image files at `b.dds` (decodes) and `c.dds` (does not).
    struct Files;

    impl FileSource for Files {
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            match path {
                "a.gfx" => Some(b"GFX\x08".to_vec()),
                "b.dds" | "c.dds" => Some(b"DDS ".to_vec()),
                _ => None,
            }
        }
        fn exists(&self, path: &str) -> bool {
            self.read(path).is_some()
        }
        fn list(&self, _: &str, _: &str) -> Vec<String> {
            Vec::new()
        }
        fn image(&self, path: &str) -> Result<ImageData> {
            if path != "b.dds" {
                bail!("{path}: no image");
            }
            Ok(ImageData { width: 1, height: 1, rgba: vec![1, 2, 3, 4], source: path.into() })
        }
    }

    /// Only what the load would take as an image is decoded; each image is handed out once.
    #[test]
    fn decodes_the_images_a_load_would_make_and_hands_each_out_once() {
        let files = ["a.gfx", "b.dds", "c.dds", "d.dds"].map(String::from).to_vec();
        let ahead = Ahead::start(Arc::new(Files), files).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let b = loop {
            if let Some(img) = ahead.take("b.dds") {
                break img;
            }
            assert!(std::time::Instant::now() < deadline, "b.dds not decoded");
            std::thread::yield_now();
        };
        assert_eq!(b.rgba, [1, 2, 3, 4]);
        assert!(ahead.take("b.dds").is_none());
        for f in ["a.gfx", "c.dds", "d.dds"] {
            assert!(ahead.take(f).is_none(), "{f}");
        }
        assert!(ahead.is_current(&Files));
        assert!(is_movie(b"CWS") && is_movie(b"FWS\x0a") && !is_movie(b"DDS ") && !is_movie(b"GF"));
    }

    /// An uncompressed SWF 8 movie with an empty stage, one frame and `tags` (each `(code, body)`, short headers).
    fn swf(tags: &[(u16, Vec<u8>)]) -> Vec<u8> {
        // RECT with 0-bit fields, 12 fps (8.8), frame count 1
        let mut body = vec![0u8, 0, 12, 1, 0];
        for (code, data) in tags {
            body.extend_from_slice(&((code << 6) | data.len() as u16).to_le_bytes());
            body.extend_from_slice(data);
        }
        body.extend_from_slice(&[0, 0]);
        let mut out = b"FWS\x08".to_vec();
        out.extend_from_slice(&(8 + body.len() as u32).to_le_bytes());
        out.extend(body);
        out
    }

    /// `ImportAssets` (57) of one asset named `name` (id 1) from `url`.
    fn import(url: &str, name: &str) -> (u16, Vec<u8>) {
        let mut b = url.as_bytes().to_vec();
        b.push(0);
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(name.as_bytes());
        b.push(0);
        (57, b)
    }

    /// A view importing `parts.swf` (a movie) and `icon.dds` (an image the load takes as an image movie), which
    /// imports the view again; `broken.gfx` does not parse.
    struct Movies;

    impl FileSource for Movies {
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            match path {
                "data/common/fe/views/a.gfx" => Some(swf(&[import("parts.swf", "x"), import("icon.dds", "y")])),
                "data/common/fe/parts.gfx" => Some(swf(&[import("views/a.gfx", "z")])),
                "data/common/fe/icon.dds" => Some(b"DDS ".to_vec()),
                "data/common/fe/broken.gfx" => Some(b"FWS\x08\x01".to_vec()),
                _ => None,
            }
        }
        fn exists(&self, path: &str) -> bool {
            self.read(path).is_some()
        }
        fn list(&self, _: &str, _: &str) -> Vec<String> {
            Vec::new()
        }
        fn image(&self, path: &str) -> Result<ImageData> {
            if path != "data/common/fe/icon.dds" {
                bail!("{path}: no image");
            }
            Ok(ImageData { width: 1, height: 1, rgba: vec![9; 4], source: path.into() })
        }
    }

    /// The view and the movie it imports are parsed once each (the import back is not walked again), the imported
    /// image is decoded, a movie that does not parse is left to the load; each is handed out once.
    #[test]
    fn parses_a_view_with_its_imports_and_images_and_hands_each_out_once() {
        let keys = ["views/a.gfx", "broken.gfx"].map(String::from).to_vec();
        let ahead = MoviesAhead::start(Arc::new(Movies), keys, HashSet::new()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let icon = loop {
            if let Some(img) = ahead.take_image("data/common/fe/icon.dds") {
                break img;
            }
            assert!(std::time::Instant::now() < deadline, "icon.dds not decoded");
            std::thread::yield_now();
        };
        assert_eq!(icon.rgba, [9; 4]);
        let view = loop {
            if let Some(m) = ahead.take_movie("data/common/fe/views/a.gfx") {
                break m;
            }
            assert!(std::time::Instant::now() < deadline, "the view not parsed");
            std::thread::yield_now();
        };
        assert_eq!(view, Movie::parse(&Movies.read("data/common/fe/views/a.gfx").unwrap()).unwrap());
        let parts = loop {
            if let Some(m) = ahead.take_movie("data/common/fe/parts.gfx") {
                break m;
            }
            assert!(std::time::Instant::now() < deadline, "the imported movie not parsed");
            std::thread::yield_now();
        };
        assert_eq!(parts.frame_count, 1);
        assert!(ahead.take_movie("data/common/fe/views/a.gfx").is_none());
        assert!(ahead.take_movie("data/common/fe/parts.gfx").is_none());
        assert!(ahead.take_image("data/common/fe/icon.dds").is_none());
        assert!(ahead.take_movie("data/common/fe/broken.gfx").is_none());
        assert!(ahead.is_current(&Movies));
    }

    /// [`Movies`] with the files read, in order.
    struct Logged(Mutex<Vec<String>>);

    impl FileSource for Logged {
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            self.0.lock().unwrap().push(path.to_string());
            Movies.read(path)
        }
        fn exists(&self, path: &str) -> bool {
            Movies.exists(path)
        }
        fn list(&self, _: &str, _: &str) -> Vec<String> {
            Vec::new()
        }
        fn image(&self, path: &str) -> Result<ImageData> {
            Movies.image(path)
        }
    }

    /// Each key is walked with what it imports before the next key; a key named twice, or reached as an import before,
    /// is parsed once; a missing file is left to the load.
    #[test]
    fn walks_each_key_with_its_imports_before_the_next() {
        let files = Logged(Mutex::new(Vec::new()));
        let keys = ["views/a.gfx", "missing.gfx", "parts.gfx", "views/a.gfx", "broken.gfx"].map(String::from).to_vec();
        let out = Mutex::new(Found::default());
        walk(&files, keys, HashSet::new(), &out);
        let read: Vec<String> = files.0.into_inner().unwrap().into_iter().filter(|p| p.ends_with(".gfx")).collect();
        let movies = ["views/a.gfx", "parts.gfx", "missing.gfx", "broken.gfx"].map(|k| format!("{FE_ROOT}{k}"));
        // `decode` reads a file first to tell a movie from an image, then the walk reads it to parse it
        let expected: Vec<String> = movies.into_iter().flat_map(|m| [m.clone(), m]).collect();
        assert_eq!(read, expected);
        let found = out.into_inner().unwrap();
        let mut parsed: Vec<&str> = found.movies.keys().map(String::as_str).collect();
        parsed.sort_unstable();
        assert_eq!(parsed, [format!("{FE_ROOT}parts.gfx"), format!("{FE_ROOT}views/a.gfx")]);
        assert_eq!(found.images.len(), 1);
    }

    /// A movie the library holds is neither read nor walked for its imports, and does not count against
    /// [`MAX_MOVIES`]: with `parts.gfx` and as many other movies held as the limit, the view and its image are still
    /// read, `parts.gfx` not.
    #[test]
    fn skips_the_movies_the_library_holds() {
        let files = Logged(Mutex::new(Vec::new()));
        let mut held: HashSet<String> = (0..MAX_MOVIES).map(|i| format!("held{i}.gfx")).collect();
        held.insert("parts.gfx".into());
        let out = Mutex::new(Found::default());
        walk(&files, vec!["views/a.gfx".into()], held, &out);
        let view = format!("{FE_ROOT}views/a.gfx");
        let icon = format!("{FE_ROOT}icon.dds");
        assert_eq!(files.0.into_inner().unwrap(), [view.clone(), view.clone(), icon.clone()]);
        let found = out.into_inner().unwrap();
        assert_eq!(found.movies.keys().collect::<Vec<_>>(), [&view]);
        assert_eq!(found.images.keys().collect::<Vec<_>>(), [&icon]);
    }
}
