pub mod feed;
pub mod reader;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use crate::art::image::Picture;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Post {
    pub kind: String,
    pub title: String,
    pub summary: String,
    pub date: String,
    pub pinned: bool,
    pub picture: Option<Picture>,
    pub link: Option<feed::Link>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct News {
    pub pinned: Option<Post>,
    pub recent: Vec<Post>,
    pub page: Option<String>,
}

// PORT(choice): the news file's limits, the launcher's own (a feed is someone else's input): at most 64 KiB of JSON,
// 16 posts read, the pinned card and 3 recent ones shown (the approved mockup shows three under the pinned card; the
// design's text says "up to two": the mockup is followed), a kind of 24 characters, a title of 120, a summary of 160
// (the website's front matter), a date of 24; a still of at most 8 MiB and 4096 px a side. The console had no
// launcher.
pub const MAX_FILE: u64 = 64 << 10;
pub const MAX_POSTS: usize = 16;
pub const RECENT: usize = 3;
const MAX_KIND: usize = 24;
const MAX_TITLE: usize = 120;
const MAX_SUMMARY: usize = 160;
const MAX_DATE: usize = 24;
pub const MAX_PICTURE_BYTES: u64 = 8 << 20;
pub const MAX_PICTURE_SIDE: usize = 4096;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    items: Vec<Item>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    kind: String,
    title: String,
    #[serde(default)]
    summary: String,
    date: String,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    image: Option<String>,
}

fn clean(text: &str, max: usize) -> String {
    feed::plain(text, max)
}

fn picture(dir: &Path, name: &str) -> Result<Picture, String> {
    let rel = Path::new(name);
    let plain = rel.components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if !plain || name.is_empty() {
        return Err(format!("{name}: not a plain path beside the news file"));
    }
    let path: PathBuf = dir.join(rel);
    let size = std::fs::metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    if size > MAX_PICTURE_BYTES {
        return Err(format!("{}: {size} bytes, more than {MAX_PICTURE_BYTES}", path.display()));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    decode_still(&bytes, MAX_PICTURE_SIDE, &path.display().to_string())
}

pub fn decode_still(bytes: &[u8], max_side: usize, what: &str) -> Result<Picture, String> {
    let too_large = |w: u32, h: u32| format!("{what}: {w} x {h}, more than {max_side} a side");
    let fits = |w: u32, h: u32| w as usize <= max_side && h as usize <= max_side && w > 0 && h > 0;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_limits(png::Limits { bytes: max_side * max_side * 8 });
        let reader = decoder.read_info().map_err(|e| format!("{what}: {e}"))?;
        let (w, h) = (reader.info().width, reader.info().height);
        if !fits(w, h) {
            return Err(too_large(w, h));
        }
        drop(reader);
        return Picture::from_png(bytes, what).map_err(|e| format!("{e:#}"));
    }
    if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::WebP);
        let (w, h) = reader.into_dimensions().map_err(|e| format!("{what}: {e}"))?;
        if !fits(w, h) {
            return Err(too_large(w, h));
        }
        let rgba = image::load_from_memory_with_format(bytes, image::ImageFormat::WebP)
            .map_err(|e| format!("{what}: {e}"))?
            .to_rgba8();
        return Picture::new(rgba.width() as usize, rgba.height() as usize, rgba.into_raw())
            .map_err(|e| format!("{e:#}"));
    }
    Err(format!("{what}: neither a PNG nor a WebP picture"))
}

impl News {
    pub fn read(path: &Path) -> Result<Self, String> {
        let size = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
        if size > MAX_FILE {
            return Err(format!("{}: {size} bytes, more than {MAX_FILE}", path.display()));
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let file: File = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let dir = path.parent().unwrap_or(Path::new("."));
        let mut news = News::default();
        for item in file.items.into_iter().take(MAX_POSTS) {
            let picture = item.image.as_deref().and_then(|name| match picture(dir, name) {
                Ok(p) => Some(p),
                Err(e) => {
                    ssx_core::eprintln!("news: {e}");
                    None
                }
            });
            let post = Post {
                kind: clean(&item.kind, MAX_KIND),
                title: clean(&item.title, MAX_TITLE),
                summary: clean(&item.summary, MAX_SUMMARY),
                date: clean(&item.date, MAX_DATE),
                pinned: item.pinned,
                picture,
                link: None,
            };
            if post.pinned && news.pinned.is_none() {
                news.pinned = Some(post);
            } else if news.recent.len() < RECENT {
                news.recent.push(post);
            }
        }
        Ok(news)
    }

    pub fn is_empty(&self) -> bool {
        self.pinned.is_none() && self.recent.is_empty()
    }
}
