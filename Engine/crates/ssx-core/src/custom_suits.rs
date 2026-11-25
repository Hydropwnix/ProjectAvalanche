//! A port addition (the Custom Event Menus mod): suits of the player's own. The shop's suits list (its jackets) starts
//! with a "+" tile, which asks what to make:
//! - "Create Custom Suit": the rider's default suit, each piece of it (hat, goggles, jacket, pants, gloves, boots,
//!   backpack) in a colour picked (one of the colourways, or any colour on a wheel), or left as it is.
//! - "Import Suit": a picture for its jacket, picked in %LOCALAPPDATA%\Project Avalanche\CustomSuits (made if it isn't
//!   there, with a note on how; a picture picked elsewhere copied in). Each picture there is a suit the shop lists (the
//!   newest first, after the "+"), its pieces' colours picked as it's bought; a picture beside it named
//!   `<name>_pants.png` draws its pants. The rider's jacket's and pants' own pictures are written there as templates
//!   (`_template_<rider>_jacket.png`, `..._pants.png`) once the rider's shown in a custom suit.
//!
//! A bought suit's look (its pieces' colours, its picture) is kept with its item's key and source in custom_suits.txt.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// A suit's pieces, as the shop names them.
pub const PIECES: [&str; 7] = ["Hat", "Goggles", "Jacket", "Pants", "Gloves", "Boots", "Backpack"];
pub const JACKET: usize = 2;
pub const PANTS: usize = 3;

/// A rider's model's part (its boarder slot's name) as a suit's piece, if it's one.
pub fn piece_of(slot: &str) -> Option<usize> {
    Some(match slot {
        "headgear" => 0,
        "goggles" => 1,
        "jackets" => 2,
        "pants" => 3,
        "gloves" => 4,
        "boots" => 5,
        "oxygentank" | "thermal" => 6,
        _ => return None,
    })
}

/// The colourways each piece can be made in (its name, its colour), the darks to the lights, round the colours.
pub const COLOURWAYS: [(&str, [u8; 3]); 44] = [
    ("Black", [0x14, 0x14, 0x16]),
    ("Charcoal", [0x33, 0x34, 0x38]),
    ("Graphite", [0x4a, 0x4f, 0x55]),
    ("Grey", [0x80, 0x82, 0x86]),
    ("Silver", [0xbf, 0xc3, 0xc7]),
    ("White", [0xf4, 0xf4, 0xf2]),
    ("Cream", [0xef, 0xe6, 0xcf]),
    ("Red", [0xc8, 0x1e, 0x1e]),
    ("Crimson", [0x9b, 0x11, 0x1e]),
    ("Maroon", [0x5c, 0x0f, 0x1a]),
    ("Coral", [0xff, 0x6f, 0x61]),
    ("Orange", [0xff, 0x7a, 0x00]),
    ("Burnt Orange", [0xcc, 0x55, 0x00]),
    ("Amber", [0xff, 0xb0, 0x00]),
    ("Gold", [0xd4, 0xa0, 0x17]),
    ("Yellow", [0xff, 0xe1, 0x00]),
    ("Lime", [0xa4, 0xe0, 0x00]),
    ("Neon Green", [0x39, 0xff, 0x14]),
    ("Green", [0x1f, 0x9e, 0x3a]),
    ("Forest Green", [0x1d, 0x4d, 0x2b]),
    ("Olive", [0x6b, 0x7a, 0x2a]),
    ("Army Green", [0x4b, 0x53, 0x20]),
    ("Mint", [0x98, 0xe4, 0xc4]),
    ("Teal", [0x00, 0x80, 0x80]),
    ("Turquoise", [0x30, 0xd5, 0xc8]),
    ("Cyan", [0x00, 0xc8, 0xff]),
    ("Sky Blue", [0x6e, 0xc6, 0xff]),
    ("Ice Blue", [0xb8, 0xe2, 0xf5]),
    ("Blue", [0x1e, 0x64, 0xdc]),
    ("Royal Blue", [0x2a, 0x3f, 0xbf]),
    ("Navy", [0x14, 0x23, 0x4b]),
    ("Indigo", [0x3f, 0x2a, 0x8c]),
    ("Purple", [0x7b, 0x2f, 0xbf]),
    ("Violet", [0x9d, 0x4e, 0xdd]),
    ("Lavender", [0xb9, 0xa3, 0xe3]),
    ("Plum", [0x5e, 0x1f, 0x4f]),
    ("Magenta", [0xd4, 0x14, 0x8c]),
    ("Hot Pink", [0xff, 0x3f, 0xa4]),
    ("Pink", [0xf7, 0xa1, 0xc4]),
    ("Brown", [0x6b, 0x42, 0x26]),
    ("Chocolate", [0x3d, 0x24, 0x16]),
    ("Tan", [0xc8, 0xa2, 0x7a]),
    ("Khaki", [0xbd, 0xb0, 0x8a]),
    ("Sand", [0xd8, 0xc3, 0x9a]),
];

/// A suit's look: each piece's colour (none, as it is), and the picture its jacket's drawn in (its file in the
/// folder), if it's an imported suit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Look {
    pub colours: [Option<[u8; 3]>; 7],
    pub picture: Option<String>,
}

/// A colour as `rrggbb`.
pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("{r:02x}{g:02x}{b:02x}")
}

fn parse_rgb(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// A look as kept: each piece's colour (`rrggbb`, or `-`), then its picture's file after a `|`.
pub fn encode(look: &Look) -> String {
    let colours: Vec<String> = look.colours.iter().map(|c| c.map_or_else(|| "-".to_string(), hex)).collect();
    match &look.picture {
        Some(p) => format!("{}|{p}", colours.join(",")),
        None => colours.join(","),
    }
}

pub fn decode(s: &str) -> Option<Look> {
    let (colours, picture) = match s.split_once('|') {
        Some((c, p)) => (c, Some(p.trim().to_string()).filter(|p| !p.is_empty())),
        None => (s, None),
    };
    let mut look = Look { picture, ..Look::default() };
    for (i, c) in colours.split(',').enumerate().take(PIECES.len()) {
        look.colours[i] = parse_rgb(c);
    }
    Some(look)
}

/// A colour's name, if it's one of the colourways.
pub fn colour_name(c: [u8; 3]) -> Option<&'static str> {
    COLOURWAYS.iter().find(|w| w.1 == c).map(|w| w.0)
}

/// A colour's hue (0 to 1, round), saturation and brightness (0 to 1).
pub fn to_hsv([r, g, b]: [u8; 3]) -> (f32, f32, f32) {
    let (r, g, b) = (f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= f32::EPSILON {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max <= f32::EPSILON { 0.0 } else { d / max };
    (h, s, max)
}

/// The icons' names' looks, by their tags' numbers (an icon's name carries a short tag, not the whole look).
static TAGGED: Mutex<BTreeMap<String, Look>> = Mutex::new(BTreeMap::new());

/// An icon's name's tag for a suit in a look of the player's (`~suit-<its look's number>`: its picture's version in
/// it, so a new picture under an old name isn't taken for the old one).
pub fn tag(look: &Look) -> String {
    let version = look.picture.as_deref().map(version).unwrap_or_default();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in encode(look).bytes().chain(version.bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let id = format!("{h:016x}");
    if let Ok(mut t) = TAGGED.lock() {
        t.insert(id.clone(), look.clone());
    }
    format!("~suit-{id}")
}

/// A tag of an icon's name (without its `~`): the look, if it's a suit's (`suit-<number>`) and its look is known.
pub fn parse_tag(t: &str) -> Option<Look> {
    let id = t.strip_prefix("suit-")?;
    TAGGED.lock().ok()?.get(id).cloned()
}

static OWNED: Mutex<Option<BTreeMap<(u32, u8), Look>>> = Mutex::new(None);
static PLAYER: Mutex<Option<Look>> = Mutex::new(None);
static PREVIEW: Mutex<Option<Look>> = Mutex::new(None);
static SHOP: Mutex<Vec<(u32, Look)>> = Mutex::new(Vec::new());

fn owned_path() -> Option<PathBuf> {
    let dir = std::env::var_os("LOCALAPPDATA")?;
    Some(Path::new(&dir).join("Project Avalanche").join("custom_suits.txt"))
}

fn with_owned<R>(f: impl FnOnce(&mut BTreeMap<(u32, u8), Look>) -> R) -> R {
    let mut g = OWNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let m = g.get_or_insert_with(|| {
        let mut m = BTreeMap::new();
        let Some(text) = owned_path().and_then(|p| std::fs::read_to_string(p).ok()) else { return m };
        for line in text.lines() {
            let Some((head, look)) = line.split_once('\t') else { continue };
            let mut w = head.split_whitespace();
            let key = w.next().and_then(|k| u32::from_str_radix(k.trim_start_matches("0x"), 16).ok());
            let src = w.next().and_then(|s| s.parse::<u8>().ok());
            if let (Some(key), Some(src), Some(look)) = (key, src, decode(look)) {
                m.insert((key, src), look);
            }
        }
        m
    });
    f(m)
}

fn save_owned(m: &BTreeMap<(u32, u8), Look>) {
    let Some(p) = owned_path() else { return };
    let text: String = m.iter().map(|((k, s), l)| format!("{k:08x} {s}\t{}\n", encode(l))).collect();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(p, text);
}

/// A bought suit's look, if it's one of the player's (its picture left out if it's gone from the folder).
pub fn owned(key: u32, src: u8) -> Option<Look> {
    let mut look = with_owned(|m| m.get(&(key, src)).cloned())?;
    if look.picture.as_deref().is_some_and(|p| !exists(p)) {
        look.picture = None;
    }
    Some(look)
}

pub fn set_owned(key: u32, src: u8, look: &Look) {
    with_owned(|m| {
        m.insert((key, src), look.clone());
        save_owned(m);
    });
}

/// A bought item no longer a suit of the player's (sold, or its key given to a new item).
pub fn clear_owned(key: u32, src: u8) {
    with_owned(|m| {
        if m.remove(&(key, src)).is_some() {
            save_owned(m);
        }
    });
}

/// The suit the player rides in this run: its look, if it's one of theirs.
pub fn set_player(look: Option<Look>) {
    if let Ok(mut p) = PLAYER.lock() {
        *p = look;
    }
}

pub fn player() -> Option<Look> {
    PLAYER.lock().ok().and_then(|p| p.clone())
}

/// A suit being made in the shop (its look as picked so far), shown on the 3-D rider meanwhile.
pub fn set_preview(look: Option<Look>) {
    if let Ok(mut p) = PREVIEW.lock() {
        *p = look;
    }
}

pub fn preview() -> Option<Look> {
    PREVIEW.lock().ok().and_then(|p| p.clone())
}

/// The shop's custom suits as listed (each one's item key there, and its look: the "+" tile's the default suit).
pub fn set_shop(list: Vec<(u32, Look)>) {
    if let Ok(mut s) = SHOP.lock() {
        *s = list;
    }
}

pub fn shop(key: u32) -> Option<Look> {
    SHOP.lock().ok()?.iter().find(|s| s.0 == key).map(|s| s.1.clone())
}

// The folder of pictures.

const EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "bmp", "tga", "webp"];
/// A picture's pants' picture's name ends so (`<name>_pants.png`).
const PANTS_SUFFIX: &str = "_pants";

pub fn dir() -> Option<PathBuf> {
    let dir = std::env::var_os("LOCALAPPDATA")?;
    Some(Path::new(&dir).join("Project Avalanche").join("CustomSuits"))
}

/// The folder, made if it isn't there (with a note on what to put in it).
pub fn ensure_dir() -> Option<PathBuf> {
    let d = dir()?;
    std::fs::create_dir_all(&d).ok()?;
    let note = d.join("README.txt");
    if !note.exists() {
        let _ = std::fs::write(
            &note,
            "Custom suits for the SSX shop (the Custom Event Menus mod).\r\n\r\n\
             In the shop's suits list, choose the + tile, then \"Import Suit\", and pick a PNG: it's copied here (if it\r\n\
             isn't here already) and its suit shows up first in the list, its pieces' colours to pick and to buy.\r\n\
             Pictures put here (PNG, JPG, BMP, TGA or WebP) show up there too. The picture's name (without its\r\n\
             extension) is the suit's name. Delete a picture and its suits go back to the rider's own jacket.\r\n\r\n\
             The picture draws the suit's jacket. A picture beside it named <name>_pants.png draws its pants.\r\n\r\n\
             _template_<rider>_jacket.png and _template_<rider>_pants.png: the rider's default suit's own pictures,\r\n\
             written here once the rider's been shown in a custom suit (hover the + tile in the shop). Paint over a\r\n\
             copy of one (same size: the parts sit where they are in it) and save it here under a name of its own.\r\n\r\n\
             \"Create Custom Suit\" needs no picture: it's the rider's default suit with each piece (hat, goggles,\r\n\
             jacket, pants, gloves, boots, backpack) in a colour you pick.\r\n",
        );
    }
    Some(d)
}

static PICKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PICKED: Mutex<Option<Option<String>>> = Mutex::new(None);

/// A picture asked for: a file picker opened in the folder (made first if it isn't there), over the game. False if
/// it couldn't be (or already is).
pub fn pick_picture() -> bool {
    use std::sync::atomic::Ordering::SeqCst;
    if PICKING.swap(true, SeqCst) {
        return false;
    }
    let Some(d) = ensure_dir() else {
        PICKING.store(false, SeqCst);
        return false;
    };
    let spawned = std::thread::Builder::new().name("custom-suit-picker".into()).spawn(move || {
        let got = crate::custom_boards::run_picker(&d, "Pick a picture for your suit's jacket")
            .and_then(|p| crate::custom_boards::import_into(&d, &p, "Custom Suit"));
        if let Ok(mut p) = PICKED.lock() {
            *p = Some(got);
        }
        PICKING.store(false, SeqCst);
    });
    if spawned.is_err() {
        PICKING.store(false, SeqCst);
    }
    spawned.is_ok()
}

/// The file picker's answer, once it's closed: `Some(Some(file))` a picture picked (in the folder now), `Some(None)`
/// cancelled.
pub fn take_picked() -> Option<Option<String>> {
    PICKED.lock().ok()?.take()
}

/// The suits' pictures in the folder (their file names), the newest first: not the templates, nor a picture's
/// pants'.
pub fn list() -> Vec<String> {
    let Some(d) = dir() else { return Vec::new() };
    let Ok(read) = std::fs::read_dir(&d) else { return Vec::new() };
    let mut found: Vec<(std::time::SystemTime, String)> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let ext = Path::new(&name).extension()?.to_string_lossy().to_lowercase();
            if name.starts_with("_template")
                || !EXTENSIONS.contains(&ext.as_str())
                || stem(&name).to_lowercase().ends_with(PANTS_SUFFIX)
            {
                return None;
            }
            let when = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            Some((when, name))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().map(|f| f.1).collect()
}

/// A picture's full path.
pub fn path(name: &str) -> Option<PathBuf> {
    Some(dir()?.join(name))
}

pub fn exists(name: &str) -> bool {
    path(name).is_some_and(|p| p.is_file())
}

/// A picture's name without its extension.
pub fn stem(name: &str) -> String {
    crate::custom_boards::stem(name)
}

/// The picture drawing a picture's suit's pants (`<its name>_pants.<any picture's extension>`), if there's one.
pub fn pants_of(name: &str) -> Option<String> {
    let s = stem(name);
    EXTENSIONS.iter().map(|e| format!("{s}{PANTS_SUFFIX}.{e}")).find(|n| exists(n))
}

/// Which picture a name's file is now (its last change and size).
pub fn version(name: &str) -> String {
    let meta = path(name).and_then(|p| std::fs::metadata(p).ok());
    let changed = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    let stamp = changed.map_or(0, |d| d.as_millis() as u64) ^ meta.map_or(0, |m| m.len()).rotate_left(40);
    format!("{stamp:x}")
}

/// A rider's template of a piece ("jacket", "pants"): its path in the folder.
pub fn template_path(rider: &str, part: &str) -> Option<PathBuf> {
    let rider: String = rider.chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-').collect();
    let rider = rider.trim().replace(' ', "_");
    Some(dir()?.join(format!("_template_{rider}_{part}.png")))
}

/// A suit's name from its picture's: "Suit" after it, unless it already says "suit"; "Glowing" before that, if it's
/// a glowing suit.
pub fn suit_name(stem: &str, glowing: bool) -> String {
    let head = match stem.rfind(" (") {
        Some(at) if stem.ends_with(')') => &stem[..at],
        _ => stem,
    };
    let has = |w: &str| head.split_whitespace().any(|x| x.eq_ignore_ascii_case(w));
    match (has("suit"), glowing && !has("glowing")) {
        (true, _) => stem.to_string(),
        (false, true) => format!("{stem} Glowing Suit"),
        (false, false) => format!("{stem} Suit"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_kept_and_read_back() {
        let mut l = Look::default();
        l.colours[2] = Some([0x12, 0xab, 0xff]);
        l.colours[6] = Some([0, 0, 0]);
        assert_eq!(decode(&encode(&l)), Some(l.clone()));
        l.picture = Some("My Suit.png".into());
        assert_eq!(decode(&encode(&l)), Some(l.clone()));
        assert_eq!(decode(&encode(&Look::default())), Some(Look::default()));
        let t = tag(&l);
        assert_eq!(parse_tag(&t[1..]), Some(l));
    }

    #[test]
    fn names() {
        assert_eq!(suit_name("Tiger", false), "Tiger Suit");
        assert_eq!(suit_name("Tiger", true), "Tiger Glowing Suit");
        assert_eq!(suit_name("Custom Suit (2)", false), "Custom Suit (2)");
    }

    #[test]
    fn hsv_round() {
        let (h, s, v) = to_hsv([255, 0, 0]);
        assert!(h.abs() < 1e-4 && (s - 1.0).abs() < 1e-4 && (v - 1.0).abs() < 1e-4);
        for (_, c) in COLOURWAYS {
            let (h, s, v) = to_hsv(c);
            let back = crate::board_glow::from_hsv(h, s, v);
            for k in 0..3 {
                assert!((i32::from(back[k]) - i32::from(c[k])).abs() <= 1, "{c:?} {back:?}");
            }
        }
    }
}
