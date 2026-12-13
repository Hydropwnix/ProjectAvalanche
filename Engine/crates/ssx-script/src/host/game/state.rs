use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use ssx_content::ContentId;

pub const STATES: &[&str] = &["boot", "main_menu", "menu", "loading", "ride", "paused", "results"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellView {
    pub state: &'static str,
    pub view: Option<String>,
    pub session: bool,
    pub event: Option<String>,
}

impl Default for ShellView {
    fn default() -> Self {
        ShellView { state: "boot", view: None, session: false, event: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenView {
    pub width: u32,
    pub height: u32,
    pub stage: [f32; 4],
}

pub const MAX_PROFILE_RIDERS: usize = 256;
pub const MAX_PROFILE_ITEMS: usize = 8192;

#[derive(Clone, Debug, PartialEq)]
pub struct RiderProfileView {
    pub id: ContentId,
    pub name: String,
    pub xp: i64,
    pub level: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileView {
    pub credits: i64,
    pub riders: Vec<RiderProfileView>,
    pub items: Vec<ContentId>,
    pub made: Vec<super::items::MadeView>,
    pub generated: Vec<ssx_content::live::view::GeneratedLook>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SongId {
    text: String,
    source: SongSource,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SongSource {
    Content(ContentId),
    User(ssx_content::user::UserId),
}

impl SongId {
    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn source(&self) -> &SongSource {
        &self.source
    }
}

impl From<ContentId> for SongId {
    fn from(id: ContentId) -> Self {
        SongId { text: id.as_str().to_string(), source: SongSource::Content(id) }
    }
}

impl From<ssx_content::user::UserId> for SongId {
    fn from(id: ssx_content::user::UserId) -> Self {
        SongId { text: id.to_string(), source: SongSource::User(id) }
    }
}

impl std::fmt::Display for SongId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SongView {
    pub package: String,
    pub id: SongId,
    pub position: f64,
    pub length: f64,
    pub playing: bool,
    pub volume: f32,
    pub held: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MusicOrder {
    Play { package: String, id: SongId, from: f64, fade: f32 },
    Pause { package: String },
    Resume { package: String },
    Stop { package: String, fade: f32 },
    Seek { package: String, seconds: f64 },
    Volume { package: String, volume: f32 },
}

pub const MENU_SOUNDS: [(&str, i32); 3] = [("move", 0), ("select", 2), ("back", 4)];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OrderClass {
    Play,
    Seek,
    Control,
}

// PORT(choice): music.play 4 a second, music.seek 10 a second and 30 controls (pause / resume / stop / volume) a
// second per package: a play reads and opens a song on a loader (one load in flight, a later order waits as the song
// wanted), a seek restarts the decoder at the place (one in flight, the last wins), a control is a flag on the mixer;
// 10 seeks a second follow a scrub bar, 30 controls a slider moved every other frame. The console had no scripts.
pub const ORDER_CAPS: [(OrderClass, usize); 3] =
    [(OrderClass::Play, 4), (OrderClass::Seek, 10), (OrderClass::Control, 30)];

#[derive(Default)]
pub struct OrderWindow {
    at: BTreeMap<(String, OrderClass), VecDeque<Duration>>,
}

impl OrderWindow {
    pub fn take(&mut self, package: &str, class: OrderClass, now: Duration) -> Result<(), String> {
        let cap = ORDER_CAPS.iter().find(|(c, _)| *c == class).map_or(1, |(_, n)| *n);
        let q = self.at.entry((package.to_string(), class)).or_default();
        while q.front().is_some_and(|t| now.saturating_sub(*t) >= Duration::from_secs(1)) {
            q.pop_front();
        }
        if q.len() >= cap {
            return Err(format!("at most {cap} such music orders a second per package"));
        }
        q.push_back(now);
        Ok(())
    }

    pub fn forget(&mut self, package: &str) {
        self.at.retain(|(p, _), _| p != package);
    }
}

#[derive(Default)]
pub struct Level2 {
    pub last_shell: Option<ShellView>,
    pub music_owner: Option<String>,
    pub orders: OrderWindow,
    pub profile: Option<Arc<ProfileView>>,
    pub front: Option<String>,
    pub song_card: std::collections::BTreeSet<String>,
    /// The packages switching the game's own menu music off (`music.setGameMenuMusic`).
    pub menu_music_off: std::collections::BTreeSet<String>,
    pub menu_keys: std::collections::BTreeSet<String>,
    pub menu_frame: super::MenuKeysFrame,
    pub engaged: Engaged,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Engaged {
    #[default]
    None,
    Every,
    Package(String),
}

impl Level2 {
    pub fn engages(&self, package: &str) -> bool {
        match &self.engaged {
            Engaged::None => false,
            Engaged::Every => true,
            Engaged::Package(p) => p == package,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_engages_the_packages_it_reaches() {
        let mut l2 = Level2::default();
        assert!(!l2.engages("a"), "no press handed out");
        l2.engaged = Engaged::Every;
        assert!(l2.engages("a") && l2.engages("b"));
        l2.engaged = Engaged::Package("a".into());
        assert!(l2.engages("a") && !l2.engages("b") && !l2.engages(""));
    }
}
