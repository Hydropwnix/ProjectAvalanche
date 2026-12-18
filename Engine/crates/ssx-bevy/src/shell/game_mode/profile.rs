use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use ssx_assets::profiles::{Lease, Migrated, ProfileId, Store};

pub struct Played {
    pub save: PathBuf,
    pub lease: Option<Lease>,
    pub note: String,
}

pub fn parse_id(arg: Option<&str>) -> Result<Option<ProfileId>> {
    arg.map(|s| {
        ProfileId::parse(s)
            .ok_or_else(|| anyhow!("--profile {}: not a profile id (16 of 0-9 a-f)", ssx_core::text::quoted_max(s, 64)))
    })
    .transpose()
}

pub fn resolve(app_dir: &Path, save: Option<&Path>, id: Option<&ProfileId>) -> Result<Played> {
    if let Some(save) = save {
        ssx_assets::profiles::newer::check(save).map_err(|e| anyhow!("the save: {e}"))?;
        let note = format!("profiles: none (--save {}): the name is settings.json's", save.display());
        return Ok(Played { save: save.to_path_buf(), lease: None, note });
    }
    let store = Store::new(app_dir);
    let (lease, migrated) = store.lease(id).map_err(|e| anyhow!("the profile: {e}"))?;
    let name = match lease.name.as_deref() {
        Some(n) => ssx_core::text::quoted_max(n, 64).to_string(),
        None => "no name yet".to_owned(),
    };
    let mut note = format!("profiles: playing {} ({name}), {}", lease.id, lease.save.display());
    if let Some(m) = &migrated {
        note.push_str(&format!("; {}", migrated_line(m)));
    }
    Ok(Played { save: lease.save.clone(), lease: Some(lease), note })
}

fn migrated_line(m: &Migrated) -> String {
    let name = match (&m.name, &m.name_note) {
        (Some(_), _) => "settings.json's player name taken".to_owned(),
        (None, Some(why)) => format!("no name taken ({why})"),
        (None, None) => "no name in settings.json".to_owned(),
    };
    let copied =
        if m.copied.is_empty() { "nothing to copy".to_owned() } else { format!("copied {}", m.copied.join(", ")) };
    format!("made from Saves/ ({copied}; {name})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_checked_before_anything_is_read() {
        assert!(parse_id(None).unwrap().is_none());
        assert_eq!(parse_id(Some("0123456789abcdef")).unwrap().unwrap().as_str(), "0123456789abcdef");
        for bad in ["../x", "", "0123456789ABCDEF", "0123456789abcdef0"] {
            assert!(parse_id(Some(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_save_file_plays_without_a_profile_and_a_profile_is_leased() {
        let dir = std::env::temp_dir().join(format!("ssx-game-profile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mine.sav");
        let p = resolve(&dir, Some(&file), None).unwrap();
        assert!(p.lease.is_none() && p.save == file);
        assert!(!dir.join("Profiles").exists(), "--save touches no profile");
        let p = resolve(&dir, None, None).unwrap();
        let lease = p.lease.expect("leased");
        assert_eq!(p.save, dir.join("Profiles").join(lease.id.as_str()).join("ssxvprofile"));
        assert!(p.note.contains("made from Saves/ (nothing to copy; no name in settings.json)"), "{}", p.note);
        let e = resolve(&dir, None, Some(&lease.id)).err().expect("refused").to_string();
        assert!(e.contains("the game is playing this profile"), "{e}");
        let unknown = ProfileId::parse("0123456789abcdef").unwrap();
        assert!(resolve(&dir, None, Some(&unknown)).is_err());
        drop(lease);
        assert!(resolve(&dir, None, None).unwrap().lease.is_some(), "free again once the first lets it go");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_profiles_keep_their_saves_and_ghosts_apart() {
        let dir = std::env::temp_dir().join(format!("ssx-game-profiles-apart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::new(&dir);
        let first = store.open().unwrap().list.active;
        let (_, second) = store.create("Mac").unwrap();
        let a = resolve(&dir, None, Some(&first)).unwrap();
        let b = resolve(&dir, None, Some(&second)).unwrap();
        assert!(b.note.contains("(\"Mac\")"), "{}", b.note);
        let (ga, gb) = (super::super::ghosts::ghosts_path(&a.save), super::super::ghosts::ghosts_path(&b.save));
        assert_eq!(ga, dir.join("Profiles").join(first.as_str()).join("ssxvghosts"));
        assert_eq!(gb, dir.join("Profiles").join(second.as_str()).join("ssxvghosts"));
        for (save, ghosts, other) in [(&a.save, &ga, &b.save), (&b.save, &gb, &a.save)] {
            assert_eq!(save.parent(), ghosts.parent(), "the ghosts beside their save");
            assert_ne!(save.parent(), other.parent(), "never in the other profile's folder");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
