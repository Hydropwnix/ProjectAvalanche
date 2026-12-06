use std::fmt;
use std::str::FromStr;

use crate::hash::ContentHash;
use crate::id::{ContentId, IdError, Kind, MAX_ID_LEN, PORT_NAMESPACE, valid_namespace};

pub const ITEM: &str = "item";
pub const MAX_NAME: usize = 64;

// PORT(choice): a package keeps at most 256 run-time items in a profile (`equip_generated` takes 500 new rows per open,
// its `maxinsert`). An item replaces at most 8 textures: a disc item's look has at most 2 materials in its slots (a
// suit's jacket and pants; 54 looks, 38 materials read) times the 4 texture parameters. A title is at most 64
// characters and 256 bytes: the names the game gives items are at most 63 characters (the generator's in every
// language and name variant, a suit's version at five digits; the longest 59, Spanish; the fixed items' 40, Italian).
// A material name is 1 to 64 characters of [A-Za-z0-9_.-] (the disc's look materials are of a-z 0-9 _, at most 24
// characters). An item's texture is at most 2048 pixels a side (a package's image's cap, round modfiles1) and its
// PNG copy at most 20 MiB (2048² RGBA8 is 16 MiB, stored uncompressed with PNG's filter bytes and zlib's blocks);
// the copies a package's items name hold at most 256 MiB and a profile's at most 1 GiB. The console had no run-time
// items.
pub const MAX_ITEMS: usize = 256;
pub const MAX_TEXTURES: usize = 8;
pub const MAX_TITLE_CHARS: usize = 64;
pub const MAX_TITLE_BYTES: usize = 256;
pub const MAX_MATERIAL: usize = 64;
pub const MAX_TEXTURE_SIDE: u32 = 2048;
pub const MAX_TEXTURE_FILE: u64 = 20 << 20;
pub const MAX_PACKAGE_TEXTURE_BYTES: u64 = 256 << 20;
pub const MAX_PROFILE_TEXTURE_BYTES: u64 = 1 << 30;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemTexture {
    pub material: String,
    pub param: TextureParam,
    pub texture: ContentId,
}

impl ItemTexture {
    pub fn checked(&self) -> Result<(), String> {
        check_material(&self.material)?;
        if texture_hash(&self.texture).is_none() {
            return Err(format!("{}: not an item texture's id (ava:texture/item/<hash>)", self.texture));
        }
        Ok(())
    }
}

pub fn check_material(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.len() <= MAX_MATERIAL
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
    if ok { Ok(()) } else { Err(format!("a material's name is 1 to {MAX_MATERIAL} characters of A-Z a-z 0-9 _ . -")) }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemId {
    package: String,
    name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ItemIdError {
    #[error(transparent)]
    Id(#[from] IdError),
    #[error("{0:?} is not an item's id (<package>:item/<name>)")]
    NotAnItem(String),
    #[error("an item's name is 1 to {MAX_NAME} characters of a-z 0-9 _ -, beginning with a letter or a digit")]
    Name,
}

pub fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

impl ItemId {
    pub fn new(package: &str, name: &str) -> Result<ItemId, ItemIdError> {
        Self::parse(&format!("{package}:{ITEM}/{name}"))
    }

    pub fn parse(s: &str) -> Result<ItemId, ItemIdError> {
        if s.is_empty() {
            return Err(IdError::Empty.into());
        }
        if s.len() > MAX_ID_LEN {
            return Err(IdError::TooLong(s.len()).into());
        }
        let (ns, rest) = s.split_once(':').ok_or(IdError::NoNamespace)?;
        if !valid_namespace(ns) {
            return Err(IdError::BadNamespace(ns.to_string()).into());
        }
        match rest.split_once('/') {
            Some((ITEM, name)) if name_ok(name) => Ok(ItemId { package: ns.to_string(), name: name.to_string() }),
            Some((ITEM, _)) => Err(ItemIdError::Name),
            _ => Err(ItemIdError::NotAnItem(s.to_string())),
        }
    }

    pub fn is_item_text(s: &str) -> bool {
        s.split_once(':').and_then(|(_, rest)| rest.split_once('/')).is_some_and(|(k, _)| k == ITEM)
    }

    pub fn package(&self) -> &str {
        &self.package
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{ITEM}/{}", self.package, self.name)
    }
}

impl FromStr for ItemId {
    type Err = ItemIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        ItemId::parse(s)
    }
}

fn hidden(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}')
        || matches!(c, '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}')
}

pub fn check_title(title: &str) -> Result<(), String> {
    let chars = title.chars().count();
    if title.trim().is_empty() {
        return Err("an item's title is not empty".into());
    }
    if chars > MAX_TITLE_CHARS || title.len() > MAX_TITLE_BYTES {
        return Err(format!(
            "an item's title is at most {MAX_TITLE_CHARS} characters and {MAX_TITLE_BYTES} bytes ({chars}, {})",
            title.len()
        ));
    }
    if let Some((i, c)) = title.char_indices().find(|(_, c)| c.is_control() || hidden(*c)) {
        return Err(format!("an item's title holds the control or format character U+{:04X} at byte {i}", c as u32));
    }
    if title.trim() != title {
        return Err("an item's title does not begin or end with a space".into());
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextureParam {
    Diffuse,
    Normal,
    Specular,
    AmbOcclusion,
}

impl TextureParam {
    pub const ALL: [TextureParam; 4] =
        [TextureParam::Diffuse, TextureParam::Normal, TextureParam::Specular, TextureParam::AmbOcclusion];
    pub const NAMES: [&'static str; 4] = ["diffuseTexture", "normalTexture", "specularTexture", "ambOcclusionTexture"];

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    pub fn from_name(s: &str) -> Option<TextureParam> {
        Self::NAMES.iter().position(|n| *n == s).map(|i| Self::ALL[i])
    }
}

const TEXTURE_FOLDER: &str = "item";

pub fn texture_id(hash: &ContentHash) -> Result<ContentId, IdError> {
    ContentId::new(PORT_NAMESPACE, Kind::Texture, &format!("{TEXTURE_FOLDER}/{hash}"))
}

pub fn texture_hash(id: &ContentId) -> Option<ContentHash> {
    if id.namespace() != PORT_NAMESPACE || id.kind() != Kind::Texture {
        return None;
    }
    parse_hash(id.path().strip_prefix(TEXTURE_FOLDER)?.strip_prefix('/')?)
}

pub fn parse_hash(hex: &str) -> Option<ContentHash> {
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(ContentHash(out))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemDraw {
    pub textures: Vec<ItemTexture>,
    pub look: Option<std::sync::Arc<WornLook>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WornLook {
    pub item: ItemId,
    pub look: look::ItemLook,
}

pub mod copies;
pub mod look;

#[cfg(test)]
mod tests;
