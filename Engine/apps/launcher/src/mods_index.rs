use eframe::egui;
use sha2::{Digest, Sha256};
use ssx_core::{MODS_INDEX_PUBLIC_KEY, MODS_INDEX_SIGNATURE_URL, MODS_INDEX_URL, MODS_MEDIA_BASE};
use ssx_modindex::{Index, Media, Site};

use crate::jobs::Background;
use crate::update::github;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Addresses {
    pub index: String,
    pub signature: String,
    pub media: String,
    pub key: [u8; 32],
}

impl Addresses {
    pub fn media_url(&self, file: &str) -> String {
        format!("{}{file}", self.media)
    }
}

pub fn addresses() -> Result<Addresses, String> {
    addresses_from(|name| std::env::var(name).ok())
}

pub fn addresses_from(env: impl Fn(&str) -> Option<String>) -> Result<Addresses, String> {
    #[cfg(ssx_mods_test_registry)]
    if let Some(addresses) = test_addresses(&env) {
        return addresses;
    }
    let _ = &env;
    Ok(Addresses {
        index: MODS_INDEX_URL.to_string(),
        signature: MODS_INDEX_SIGNATURE_URL.to_string(),
        media: MODS_MEDIA_BASE.to_string(),
        key: MODS_INDEX_PUBLIC_KEY,
    })
}

// PORT(choice): a development build's registry is reached over plain HTTP on this computer, with its own key; the
// console had no mods index and no launcher.
#[cfg(ssx_mods_test_registry)]
fn test_addresses(env: &impl Fn(&str) -> Option<String>) -> Option<Result<Addresses, String>> {
    let base = env("SSX_MODS_TEST_REGISTRY")?;
    let key = env("SSX_MODS_TEST_KEY").unwrap_or_default();
    Some(test_addresses_of(&base, &key))
}

#[cfg(ssx_mods_test_registry)]
pub fn test_registry_base(env: &impl Fn(&str) -> Option<String>) -> Option<Result<String, String>> {
    env("SSX_MODS_TEST_REGISTRY").map(|base| loopback_base(&base))
}

#[cfg(ssx_mods_test_registry)]
fn test_addresses_of(base: &str, key_b64: &str) -> Result<Addresses, String> {
    use base64::Engine as _;
    let base = loopback_base(base)?;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(key_b64.trim())
        .map_err(|_| "SSX_MODS_TEST_KEY is not base64".to_string())?;
    let len = raw.len();
    let key: [u8; 32] = raw.try_into().map_err(|_| format!("SSX_MODS_TEST_KEY is {len} bytes, not 32"))?;
    Ok(Addresses {
        index: format!("{base}index.json"),
        signature: format!("{base}index.json.sig"),
        media: format!("{base}media/"),
        key,
    })
}

#[cfg(ssx_mods_test_registry)]
fn loopback_base(text: &str) -> Result<String, String> {
    let shape = "SSX_MODS_TEST_REGISTRY is not http://127.0.0.1:<port>/ or http://[::1]:<port>/";
    let rest = text.strip_prefix("http://").ok_or(shape)?;
    let rest = rest.strip_suffix('/').ok_or(shape)?;
    let (host, port) = rest.rsplit_once(':').ok_or(shape)?;
    if host != "127.0.0.1" && host != "[::1]" {
        return Err("SSX_MODS_TEST_REGISTRY is not a loopback address".into());
    }
    let digits = !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit());
    let valid = digits && !port.starts_with('0') && port.parse::<u16>().is_ok_and(|p| p != 0);
    if !valid {
        return Err("SSX_MODS_TEST_REGISTRY's port is not 1 to 65535".into());
    }
    Ok(text.to_string())
}

pub trait Http: Sync {
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, String>;
}

pub struct Ureq;

impl Http for Ureq {
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, String> {
        github::fetch_capped(url, max)
    }
}

#[derive(Clone)]
pub struct Loaded {
    pub index: Index,
    pub addresses: Addresses,
    pub site: Option<Site>,
    pub site_note: Option<String>,
}

pub fn load_with(http: &dyn Http, addresses: &Addresses) -> Result<Loaded, String> {
    let bytes = http.get(&addresses.index, ssx_modindex::MAX_INDEX_BYTES)?;
    let signature = http.get(&addresses.signature, ssx_modindex::MAX_SIGNATURE_BYTES)?;
    let signature = std::str::from_utf8(&signature).map_err(|_| "index.json.sig is not text".to_string())?;
    let index = ssx_modindex::verify_and_read(&bytes, signature, &addresses.key).map_err(|e| e.to_string())?;
    let (site, site_note) = match load_site(http, addresses, &index) {
        Ok(site) => (Some(site), None),
        Err(e) => (None, Some(e)),
    };
    Ok(Loaded { index, addresses: addresses.clone(), site, site_note })
}

pub fn load_site(http: &dyn Http, addresses: &Addresses, index: &Index) -> Result<Site, String> {
    let base = &addresses.index[..addresses.index.rfind('/').map_or(addresses.index.len(), |i| i + 1)];
    let url = format!("{base}{}", index.extras.site.file);
    let bytes = http.get(&url, ssx_modindex::MAX_SITE_BYTES)?;
    let got: [u8; 32] = Sha256::digest(&bytes).into();
    if got != index.extras.site.sha256 {
        return Err(format!("{url}: not the file the signed index names"));
    }
    ssx_modindex::read_site(&bytes, &index.names()).map_err(|e| e.to_string())
}

pub fn start_load(ctx: &egui::Context) -> Background<Result<Loaded, String>> {
    let addresses = addresses();
    Background::spawn(ctx, move || load_with(&Ureq, &addresses?))
}

pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

// PORT(choice): 8 MiB for one WebP picture, at most 512 px a side once decoded; the console had no mod browser and no
// pictures from the network.
pub const MAX_MEDIA_BYTES: u64 = 8 << 20;
pub const MAX_PICTURE_SIDE: u32 = 512;

pub fn fetch_media(http: &dyn Http, addresses: &Addresses, media: &Media) -> Result<Picture, String> {
    fetch_media_bytes(http, addresses, media).map(|(_, picture)| picture)
}

pub fn fetch_media_bytes(http: &dyn Http, addresses: &Addresses, media: &Media) -> Result<(Vec<u8>, Picture), String> {
    let bytes = http.get(&addresses.media_url(&media.file), MAX_MEDIA_BYTES)?;
    let got: [u8; 32] = Sha256::digest(&bytes).into();
    if hex(&got) != media.file[..64] {
        return Err("the picture's bytes are not the file the index names".into());
    }
    let picture = decode_media(&bytes, media)?;
    Ok((bytes, picture))
}

pub fn decode_media(bytes: &[u8], media: &Media) -> Result<Picture, String> {
    let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::WebP);
    let (w, h) = reader.into_dimensions().map_err(|e| format!("not a WebP picture: {e}"))?;
    if w > media.width || h > media.height {
        return Err(format!("the picture is {w} x {h}, the index says at most {} x {}", media.width, media.height));
    }
    let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::WebP)
        .map_err(|e| format!("not a WebP picture: {e}"))?;
    let (w, h) = (decoded.width(), decoded.height());
    if w > media.width || h > media.height || w == 0 || h == 0 {
        return Err(format!("the picture decodes to {w} x {h}, the index says {} x {}", media.width, media.height));
    }
    let scaled =
        if w.max(h) > MAX_PICTURE_SIDE { decoded.thumbnail(MAX_PICTURE_SIDE, MAX_PICTURE_SIDE) } else { decoded };
    let rgba = scaled.to_rgba8();
    Ok(Picture { width: rgba.width() as usize, height: rgba.height() as usize, rgba: rgba.into_raw() })
}

pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(char::from_digit(u32::from(b >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(b & 0xf), 16).unwrap_or('0'));
    }
    out
}

#[derive(Default)]
pub struct Textures {
    map: std::collections::BTreeMap<String, Option<egui::TextureHandle>>,
}

impl Textures {
    pub fn get(&self, file: &str) -> Option<&egui::TextureHandle> {
        self.map.get(file)?.as_ref()
    }

    pub fn known(&self, file: &str) -> bool {
        self.map.contains_key(file)
    }

    pub fn refuse(&mut self, file: &str) {
        self.map.insert(file.to_string(), None);
    }

    pub fn insert(&mut self, ctx: &egui::Context, file: &str, picture: Picture) {
        if self.map.contains_key(file) {
            return;
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([picture.width, picture.height], &picture.rgba);
        let texture = ctx.load_texture(file.to_string(), image, egui::TextureOptions::LINEAR);
        self.map.insert(file.to_string(), Some(texture));
    }

    pub fn handle(&self, file: &str) -> Option<egui::TextureHandle> {
        self.get(file).cloned()
    }
}

// PORT(choice): 512 pictures kept in memory for the session (a 512-px RGBA picture is at most 1 MiB); the console had
// no pictures from the network.
pub const MAX_PICTURES: usize = 512;

pub type Fetched = (String, Result<Picture, String>);

#[derive(Default)]
pub struct Queue {
    files: std::collections::VecDeque<(String, Media)>,
    in_flight: Option<(String, Background<Fetched>)>,
    started: usize,
}

impl Queue {
    pub fn want(&mut self, textures: &Textures, file: &str, media: &Media) {
        if textures.known(file) || self.started >= MAX_PICTURES {
            return;
        }
        if self.in_flight.as_ref().is_some_and(|(f, _)| f == file) || self.files.iter().any(|(f, _)| f == file) {
            return;
        }
        self.files.push_back((file.to_string(), media.clone()));
    }

    pub fn start_next(&mut self, ctx: &egui::Context, addresses: &Addresses) {
        if self.in_flight.is_some() {
            return;
        }
        let Some((file, media)) = self.files.pop_front() else { return };
        let addresses = addresses.clone();
        let name = file.clone();
        self.started += 1;
        let job = Background::spawn(ctx, move || {
            let picture = fetch_media(&Ureq, &addresses, &media);
            (file, picture)
        });
        self.in_flight = Some((name, job));
    }

    pub fn busy(&self) -> bool {
        self.in_flight.is_some()
    }

    pub fn poll(&mut self) -> Option<Fetched> {
        let (_, job) = self.in_flight.as_ref()?;
        let done = job.take()?;
        self.in_flight = None;
        Some(done)
    }

    pub fn waiting(&self) -> usize {
        self.files.len()
    }
}

#[cfg(test)]
mod tests;
