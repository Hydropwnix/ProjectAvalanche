mod list;
mod migrate;
pub mod newer;
pub mod reset;
mod store;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use ssx_files::newer::Newer;

pub use list::{Entry, List};
pub use migrate::{Migrated, Repaired, STAGING};
pub use store::{Held, Lease, Opened, Store};

pub const PROFILES_DIR: &str = "Profiles";
pub const LIST_FILE: &str = "profiles.toml";
pub const LOCK_FILE: &str = "Profiles.lock";
pub const IN_USE_FILE: &str = "in-use.lock";
pub const SAVE_FILE: &str = "ssxvprofile";
pub const PROFILE_FILES: [&str; 3] = [SAVE_FILE, "ssxvprofile.mods.toml", "ssxvghosts"];
pub const OLD_SAVES_DIR: &str = "Saves";
pub const FORMAT: i64 = 1;
pub const MAX_LIST_BYTES: u64 = 64 << 10;

// PORT(choice): 32 profiles (a household's players with room to spare; the list stays small enough to be read in every
// launcher frame it is shown); the console's profiles were the dashboard's, any number on its storage devices.
pub const MAX_PROFILES: usize = 32;

// PORT(choice): the folder is named by 64 random bits written as 16 hex digits, never by the player's text (no path,
// no reserved or case-folded name can come from a name); the console's profiles were the dashboard's, known by XUIDs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProfileId(String);

impl ProfileId {
    pub const LEN: usize = 16;

    pub fn parse(s: &str) -> Option<Self> {
        let ok = s.len() == Self::LEN && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        ok.then(|| ProfileId(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn generate(taken: impl Fn(&ProfileId) -> bool) -> Option<Self> {
        use std::hash::BuildHasher;
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        for _ in 0..64 {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let bits = std::hash::RandomState::new().hash_one((nanos, std::process::id(), n));
            let id = ProfileId(format!("{bits:016x}"));
            if !taken(&id) {
                return Some(id);
            }
        }
        None
    }
}

impl std::fmt::Display for ProfileId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug)]
pub enum ProfileError {
    List(String),
    Newer(PathBuf, Newer),
    NoList,
    Unwritable(String),
    NotFound(ProfileId),
    InUse(ProfileId),
    LastProfile,
    Full,
    Name(ssx_core::name::Refusal),
    NameTaken(String),
    Busy,
    Foreign(PathBuf, &'static str),
    Io(String),
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown =
            |p: &PathBuf| ssx_core::text::shown_max(&p.to_string_lossy(), ssx_core::text::PATH_CHARS).to_string();
        match self {
            ProfileError::List(why) => write!(f, "the profiles list cannot be read: {why}"),
            ProfileError::Newer(p, newer) => write!(
                f,
                "{}: {newer}. Use that version, or put back a backup from before it in the launcher (Online, Profile & \
                 links)",
                shown(p)
            ),
            ProfileError::NoList => write!(f, "the folder {PROFILES_DIR} has no {LIST_FILE}"),
            ProfileError::Unwritable(why) => {
                write!(f, "the profiles list would not read back as written ({why}); the list was left as it was")
            }
            ProfileError::NotFound(id) => write!(f, "no profile {id} in the list"),
            ProfileError::InUse(_) => write!(f, "the game is playing this profile; close the game first"),
            ProfileError::LastProfile => write!(f, "the last profile cannot be deleted; create another one first"),
            ProfileError::Full => write!(f, "the list holds {MAX_PROFILES} profiles, the most it can hold"),
            ProfileError::Name(r) => write!(f, "{r}"),
            ProfileError::NameTaken(n) => {
                write!(f, "another profile is named {}", ssx_core::text::shown(n))
            }
            ProfileError::Busy => write!(f, "another program is changing the profiles; try again"),
            ProfileError::Foreign(p, what) => {
                write!(f, "{} is not {what} (a link or something else is there)", shown(p))
            }
            ProfileError::Io(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for ProfileError {}

impl From<ssx_files::Error> for ProfileError {
    fn from(e: ssx_files::Error) -> Self {
        ProfileError::Io(ssx_core::text::message(&e.to_string()).to_string())
    }
}
