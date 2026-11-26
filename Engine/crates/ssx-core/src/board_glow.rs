//! A port addition (the Custom Event Menus mod): a glow round a bought board's sides (its rails, not its top or base), in
//! a colour and brightness picked as it's bought. Each board's (by its item's key and source) is kept in
//! %LOCALAPPDATA%\Project Avalanche\board_glow.txt, a board a line (its key, its source, the colour and brightness as
//! `rrggbbll`; an older line's `rrggbb`, its brightness the one the glow first had). The
//! menus tell the game the board the player rides with (its glow, if any) as a run starts; the 3-D rider showcase and
//! the icon studio are told each rider's board's with the rider.

use std::collections::BTreeMap;
use std::sync::Mutex;

/// A glow: its colour (red, green, blue) and its brightness (0 to 255, the slider's dim end to its bright end).
pub type Glow = [u8; 4];

/// An older line's brightness (`rrggbb`, before there was a slider): as bright as the glow was then.
const FIRST_BRIGHTNESS: u8 = 34;
/// How bright a glow is (the colour's values times this, as the shader adds it).
const BRIGHTEST: f32 = 160.0;

static GLOWS: Mutex<Option<BTreeMap<(u32, u8), Glow>>> = Mutex::new(None);
/// The board the player rides with this run: its glow, if it has one.
static PLAYER: Mutex<Option<Glow>> = Mutex::new(None);

fn path() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("LOCALAPPDATA")?;
    Some(std::path::Path::new(&dir).join("Project Avalanche").join("board_glow.txt"))
}

fn load() -> BTreeMap<(u32, u8), Glow> {
    let mut m = BTreeMap::new();
    let Some(text) = path().and_then(|p| std::fs::read_to_string(p).ok()) else { return m };
    for line in text.lines() {
        let mut w = line.split_whitespace();
        let key = w.next().and_then(|k| u32::from_str_radix(k.trim_start_matches("0x"), 16).ok());
        let src = w.next().and_then(|s| s.parse::<u8>().ok());
        let colour = w.next().and_then(parse_hex);
        if let (Some(key), Some(src), Some(c)) = (key, src, colour) {
            m.insert((key, src), c);
        }
    }
    m
}

fn save(m: &BTreeMap<(u32, u8), Glow>) {
    let Some(p) = path() else { return };
    let text: String = m.iter().map(|((k, s), c)| format!("{k:08x} {s} {}\n", hex(*c))).collect();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(p, text);
}

fn with<R>(f: impl FnOnce(&mut BTreeMap<(u32, u8), Glow>) -> R) -> R {
    let mut g = GLOWS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(g.get_or_insert_with(load))
}

/// A glow as `rrggbbll` (its colour, its brightness).
pub fn hex(c: Glow) -> String {
    format!("{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3])
}

/// `rrggbbll` (or `rrggbb`, as bright as the glow first was) as a glow.
pub fn parse_hex(s: &str) -> Option<Glow> {
    let s = s.trim().trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).ok()?;
    match s.len() {
        6 => Some([(v >> 16) as u8, (v >> 8) as u8, v as u8, FIRST_BRIGHTNESS]),
        8 => Some([(v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8]),
        _ => None,
    }
}

/// How strong a glow is as the shader adds it (its colour's values times this): always at full strength (the
/// brightness a glow was bought with, from when there was a slider for it, no longer counts).
pub fn strength(_c: Glow) -> f32 {
    BRIGHTEST
}

/// The slider's place (0 to 1) as a glow's brightness.
pub fn brightness(at: f32) -> u8 {
    (at.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A bought board's glow (its item's key and source), if it has one.
pub fn colour(key: u32, src: u8) -> Option<Glow> {
    with(|m| m.get(&(key, src)).copied())
}

/// A bought board given a glow (or none).
pub fn set(key: u32, src: u8, colour: Option<Glow>) {
    with(|m| {
        match colour {
            Some(c) => m.insert((key, src), c),
            None => m.remove(&(key, src)),
        };
        save(m);
    });
}

/// The board the player rides with this run: its glow (told as the run starts).
pub fn set_player(colour: Option<Glow>) {
    if let Ok(mut p) = PLAYER.lock() {
        *p = colour;
    }
}

pub fn player() -> Option<Glow> {
    PLAYER.lock().ok().and_then(|p| *p)
}

/// A glow being picked in the shop (its colour wheel's, or as picked so far), shown on the 3-D rider's board meanwhile.
static PREVIEW: Mutex<Option<Glow>> = Mutex::new(None);

pub fn set_preview(glow: Option<Glow>) {
    if let Ok(mut p) = PREVIEW.lock() {
        *p = glow;
    }
}

pub fn preview() -> Option<Glow> {
    PREVIEW.lock().ok().and_then(|p| *p)
}

/// An icon's name's tag for a board with a glow (`~edge<rrggbbll>`).
pub fn tag(c: Glow) -> String {
    format!("~edge{}", hex(c))
}

/// A tag of an icon's name (without its `~`): the glow, if it's a glow's (`edge<rrggbbll>`).
pub fn parse_tag(t: &str) -> Option<Glow> {
    parse_hex(t.strip_prefix("edge")?)
}

/// The colour packed into one number for the shader (`r * 65536 + g * 256 + b`: whole, so exact as an f32).
pub fn packed(c: Glow) -> f32 {
    (u32::from(c[0]) * 65536 + u32::from(c[1]) * 256 + u32::from(c[2])) as f32
}

/// A colour from a hue (0 to 1, round), saturation (0 to 1) and brightness (0 to 1).
pub fn from_hsv(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let (s, v) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let byte = |x: f32| (x * 255.0).round().clamp(0.0, 255.0) as u8;
    [byte(r), byte(g), byte(b)]
}

/// Bought boards' names of their own (their type and glow in them, as picked when bought), by their items' keys and
/// sources: kept in %LOCALAPPDATA%\Project Avalanche\board_names.txt, a board a line (its key, its source, a tab, its
/// name).
static NAMES: Mutex<Option<BTreeMap<(u32, u8), String>>> = Mutex::new(None);

fn names_path() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("LOCALAPPDATA")?;
    Some(std::path::Path::new(&dir).join("Project Avalanche").join("board_names.txt"))
}

fn with_names<R>(f: impl FnOnce(&mut BTreeMap<(u32, u8), String>) -> R) -> R {
    let mut g = NAMES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let m = g.get_or_insert_with(|| {
        let mut m = BTreeMap::new();
        let Some(text) = names_path().and_then(|p| std::fs::read_to_string(p).ok()) else { return m };
        for line in text.lines() {
            let Some((head, name)) = line.split_once('\t') else { continue };
            let mut w = head.split_whitespace();
            let key = w.next().and_then(|k| u32::from_str_radix(k.trim_start_matches("0x"), 16).ok());
            let src = w.next().and_then(|s| s.parse::<u8>().ok());
            if let (Some(key), Some(src)) = (key, src)
                && !name.trim().is_empty()
            {
                m.insert((key, src), name.trim().to_string());
            }
        }
        m
    });
    f(m)
}

/// A bought board's own name, if it was given one.
pub fn name(key: u32, src: u8) -> Option<String> {
    with_names(|m| m.get(&(key, src)).cloned())
}

/// A bought item's own name, glow and picture forgotten: it was sold, or its key (the game reuses a sold item's) went
/// to a new item, which mustn't take on what the old one had (a suit bought after a named board was sold showed the
/// board's name).
pub fn forget(key: u32, src: u8) {
    if name(key, src).is_some() {
        set_name(key, src, None);
    }
    if colour(key, src).is_some() {
        set(key, src, None);
    }
    crate::custom_boards::clear_owned(key, src);
    crate::custom_suits::clear_owned(key, src);
}

/// A bought board given a name of its own (or none: the game's).
pub fn set_name(key: u32, src: u8, name: Option<String>) {
    with_names(|m| {
        match name {
            Some(n) => m.insert((key, src), n.replace(['\t', '\n', '\r'], " ")),
            None => m.remove(&(key, src)),
        };
        let Some(p) = names_path() else { return };
        let text: String = m.iter().map(|((k, s), n)| format!("{k:08x} {s}\t{n}\n")).collect();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, text);
    });
}

/// The colours last picked on the shop's colour wheels (a board's glow, a custom suit's piece or glow), the latest
/// first: shown under the wheel to pick again. Kept in %LOCALAPPDATA%\Project Avalanche\recent_colours.txt.
pub const RECENT_KEPT: usize = 5;
static RECENT: Mutex<Option<Vec<[u8; 3]>>> = Mutex::new(None);

fn recent_path() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("LOCALAPPDATA")?;
    Some(std::path::Path::new(&dir).join("Project Avalanche").join("recent_colours.txt"))
}

fn with_recent<R>(f: impl FnOnce(&mut Vec<[u8; 3]>) -> R) -> R {
    let mut g = RECENT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let v = g.get_or_insert_with(|| {
        let text = recent_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        text.split_whitespace()
            .filter_map(|w| u32::from_str_radix(w.trim_start_matches('#'), 16).ok().filter(|_| w.len() >= 6))
            .map(|v| [(v >> 16) as u8, (v >> 8) as u8, v as u8])
            .take(RECENT_KEPT)
            .collect()
    });
    f(v)
}

/// The recent colours, the latest first.
pub fn recent() -> Vec<[u8; 3]> {
    with_recent(|v| v.clone())
}

/// The colours marked favourite on the shop's colour wheels (Y on a swatch), in the order they were marked: shown
/// under the recent ones to pick again. Kept in %LOCALAPPDATA%\Project Avalanche\favourite_colours.txt.
pub const FAVOURITES_KEPT: usize = 10;
static FAVOURITES: Mutex<Option<Vec<[u8; 3]>>> = Mutex::new(None);

fn favourites_path() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("LOCALAPPDATA")?;
    Some(std::path::Path::new(&dir).join("Project Avalanche").join("favourite_colours.txt"))
}

fn with_favourites<R>(f: impl FnOnce(&mut Vec<[u8; 3]>) -> R) -> R {
    let mut g = FAVOURITES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let v = g.get_or_insert_with(|| {
        let text = favourites_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        text.split_whitespace()
            .filter_map(|w| u32::from_str_radix(w.trim_start_matches('#'), 16).ok().filter(|_| w.len() >= 6))
            .map(|v| [(v >> 16) as u8, (v >> 8) as u8, v as u8])
            .take(FAVOURITES_KEPT)
            .collect()
    });
    f(v)
}

/// The favourite colours, in the order they were marked.
pub fn favourites() -> Vec<[u8; 3]> {
    with_favourites(|v| v.clone())
}

pub fn is_favourite(c: [u8; 3]) -> bool {
    with_favourites(|v| v.contains(&c))
}

/// A colour marked favourite, or no longer (it was): whether it's one now. Past the most kept, the oldest gives way.
pub fn toggle_favourite(c: [u8; 3]) -> bool {
    with_favourites(|v| {
        let now = if v.contains(&c) {
            v.retain(|x| *x != c);
            false
        } else {
            v.push(c);
            if v.len() > FAVOURITES_KEPT {
                v.remove(0);
            }
            true
        };
        if let Some(p) = favourites_path() {
            let text: String = v.iter().map(|c| format!("{:02x}{:02x}{:02x}\n", c[0], c[1], c[2])).collect();
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(p, text);
        }
        now
    })
}

/// A colour picked: first among the recent ones (once).
pub fn add_recent(c: [u8; 3]) {
    with_recent(|v| {
        v.retain(|x| *x != c);
        v.insert(0, c);
        v.truncate(RECENT_KEPT);
        let Some(p) = recent_path() else { return };
        let text: String = v.iter().map(|c| format!("{:02x}{:02x}{:02x}\n", c[0], c[1], c[2])).collect();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, text);
    });
}
