use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use ssx_content::package::{Origin, PackageSource};
use ssx_content::policy::ClientMods;
pub use ssx_content::runtime::OverrideFrom;
use ssx_content::runtime::{Provider, RunTimeSource, SlotPicture, fits, source_name, user_kind};
use ssx_content::{Asset, ContentId, Entry, Kind, Layer};

use super::GameContent;

impl GameContent {
    pub fn set_run_time_overrides(
        &self,
        package: &str,
        overrides: &BTreeMap<ContentId, OverrideFrom>,
        user_root: Option<&Path>,
        generated: &BTreeMap<String, Generated>,
    ) -> Result<(), String> {
        let name = source_name(package);
        let found = self.with_registry(|r| {
            [Layer::ClientMods, Layer::Server].into_iter().find_map(|layer| {
                r.source_named(layer, package).map(|s| (layer, s.package_root().map(Path::to_path_buf)))
            })
        });
        let (layer, root) = found.ok_or_else(|| format!("{package} is not mounted"))?;
        let mut mounted = self.run_time.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if overrides.is_empty() {
            mounted.remove(package);
            let changed = {
                let mut registry = self.registry.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                let before = registry.ids_of(layer, &name);
                registry.unmount_beside(layer, &name);
                before
            };
            if !changed.is_empty() {
                self.note_change(changed);
            }
            return Ok(());
        }
        if layer == Layer::ClientMods && self.session_policy() == Some(ClientMods::None) {
            return Err("the server's policy keeps the client mods off for this session".into());
        }
        let root = root.ok_or_else(|| format!("{package} is not a package folder"))?;
        let source = build(package, layer, &root, overrides, user_root, generated)?;
        self.warm_for(&[&source]);
        let changed = {
            let mut registry = self.registry.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            let before = registry.ids_of(layer, &name);
            if !registry.mount_beside(layer, package, Box::new(source)) {
                return Err(format!("{package} is not mounted"));
            }
            self.mount_records(&mut registry);
            let serials = generated.iter().map(|(name, g)| (name.clone(), g.serial)).collect();
            let now = Set { overrides: overrides.clone(), serials };
            let changed = changed_ids(&before, mounted.get(package), &now);
            mounted.insert(package.to_string(), now);
            changed
        };
        if !changed.is_empty() {
            self.note_change(changed);
        }
        Ok(())
    }

    pub fn slot_picture(&self, slot: &ContentId) -> Option<(Arc<ssx_content::texture::Texture>, String)> {
        self.with_registry(|r| {
            let (m, src) = r.providers(slot).next()?;
            match src.load(slot) {
                Ok(Asset::Value(v)) => {
                    let picture = v.downcast_ref::<SlotPicture>()?;
                    Some((picture.texture.clone(), m.name.to_string()))
                }
                Ok(_) => None,
                Err(e) => {
                    self.passed_over(slot, m.name, m.layer, &e.to_string(), None);
                    None
                }
            }
        })
    }
}

#[derive(Clone, Debug)]
pub struct Generated {
    pub serial: u64,
    pub texture: Arc<ssx_content::texture::Texture>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Set {
    overrides: BTreeMap<ContentId, OverrideFrom>,
    serials: BTreeMap<String, u64>,
}

pub(super) type Mounted = std::sync::Mutex<BTreeMap<String, Set>>;

fn changed_ids(before: &BTreeSet<ContentId>, old: Option<&Set>, now: &Set) -> BTreeSet<ContentId> {
    let Some(old) = old else { return before.iter().chain(now.overrides.keys()).cloned().collect() };
    let dropped = before.iter().filter(|id| !now.overrides.contains_key(id)).cloned();
    let republished = |from: &OverrideFrom| match from {
        OverrideFrom::Generated { name } => old.serials.get(name) != now.serials.get(name),
        _ => false,
    };
    let changed = now
        .overrides
        .iter()
        .filter(|(id, from)| old.overrides.get(id) != Some(from) || !before.contains(id) || republished(from));
    dropped.chain(changed.map(|(id, _)| id.clone())).collect()
}

fn build(
    package: &str,
    layer: Layer,
    root: &Path,
    overrides: &BTreeMap<ContentId, OverrideFrom>,
    user_root: Option<&Path>,
    generated: &BTreeMap<String, Generated>,
) -> Result<RunTimeSource, String> {
    if overrides.len() > ssx_content::runtime::MAX_OVERRIDES {
        return Err(format!("more than {} run-time overrides", ssx_content::runtime::MAX_OVERRIDES));
    }
    let origin = if layer == Layer::Server { Origin::Server } else { Origin::Client };
    let opened = PackageSource::open_as(root, origin).map_err(|e| e.to_string())?;
    if opened.manifest.resource.name != package {
        return Err(format!("{} now names the package {}", root.display(), opened.manifest.resource.name));
    }
    let (mut own, mut user, mut pictures, mut made) = (BTreeMap::new(), BTreeMap::new(), Vec::new(), BTreeMap::new());
    for (target, from) in overrides {
        if !ssx_content::runtime::KINDS.contains(&target.kind()) {
            return Err(format!("{target}: a {} is not presentation", target.kind().as_str()));
        }
        let picture = ssx_content::runtime::is_movie_slot(target);
        let (provider, kind, entry) = match from {
            OverrideFrom::Own(id) => {
                if id.namespace() != package {
                    return Err(format!("{id}: not an id of {package}'s"));
                }
                let entry = opened.manifest.entry(id).cloned().ok_or_else(|| format!("{package} has no {id}"))?;
                (Provider::Own, id.kind(), entry)
            }
            OverrideFrom::Generated { name } => {
                if !fits(target, Kind::Texture) {
                    return Err(format!("{target}: a picture cannot replace it"));
                }
                let g = generated.get(name).ok_or_else(|| format!("{package}:generated/{name}: no picture"))?;
                made.insert(target.clone(), g.texture.clone());
                continue;
            }
            OverrideFrom::User { kind, file } => {
                if user_root.is_none() || !opened.manifest.permissions.files.contains(kind) {
                    return Err(format!("{package} does not declare [permissions] files {}", kind.name()));
                }
                ssx_content::user::file_name_of(*kind, file)
                    .ok_or_else(|| format!("{file}: not a user file's name"))?;
                (Provider::User, user_kind(*kind), Entry::File(format!("{}/{file}", kind.name())))
            }
        };
        if !fits(target, kind) {
            return Err(format!("{target}: a {} cannot replace it", kind.as_str()));
        }
        let key = match (picture && kind == Kind::Texture).then(|| ssx_content::runtime::slot_picture_id(target)) {
            Some(Some(id)) => {
                pictures.push((target.clone(), provider));
                id
            }
            Some(None) => return Err(format!("{target}: no picture id")),
            None => target.clone(),
        };
        let into = if provider == Provider::Own { &mut own } else { &mut user };
        into.insert(key, entry);
    }
    let user = match (user.is_empty(), user_root) {
        (false, Some(dir)) => Some(
            PackageSource::over_folder(&opened.manifest, dir, user).map_err(|e| format!("the player's files: {e}"))?,
        ),
        _ => None,
    };
    let own = (!own.is_empty()).then(|| opened.for_overrides(own));
    Ok(RunTimeSource::new(package, own, user, &pictures).with_generated(made))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_movie_slots_agree() {
        let slot = super::super::fmv::port::fe_background_id();
        assert!(ssx_content::runtime::is_movie_slot(&slot));
        for path in ssx_content::runtime::MOVIE_SLOTS {
            let id = ssx_content::ContentId::new(ssx_content::PORT_NAMESPACE, ssx_content::Kind::Movie, path).unwrap();
            assert!(super::super::fmv::port::is_slot(&id), "{id}");
        }
    }

    #[test]
    fn the_background_picture_agrees() {
        let id = super::super::textures::texture_id("frontend/textures/fe_background").unwrap();
        assert_eq!(id.as_str(), ssx_content::runtime::BACKGROUND_TEXTURE);
        assert!(ssx_content::runtime::is_background(&id));
        assert!(ssx_content::runtime::is_background(&super::super::fmv::port::fe_background_id()));
    }

    #[test]
    fn a_new_set_changes_only_the_ids_it_changes() {
        use super::Set;
        use ssx_content::ContentId;
        use ssx_content::runtime::OverrideFrom;
        use ssx_content::user::FileKind;
        use std::collections::{BTreeMap, BTreeSet};
        let id = |s: &str| s.parse::<ContentId>().unwrap();
        let user = |kind, file: &str| OverrideFrom::User { kind, file: file.into() };
        let set = |overrides: &BTreeMap<ContentId, OverrideFrom>, serial: u64| Set {
            overrides: overrides.clone(),
            serials: BTreeMap::from([("board".to_string(), serial)]),
        };
        let slot = id("ava:movie/fe_background");
        let logo = id("ssx:texture/fe/logo");
        let song = id("ssx:music/licensed/145");
        let board = id("ssx:texture/boards/b1");
        let old = BTreeMap::from([
            (slot.clone(), user(FileKind::Movie, "clip.webm")),
            (logo.clone(), user(FileKind::Image, "a.png")),
            (board.clone(), OverrideFrom::Generated { name: "board".into() }),
        ]);
        let before: BTreeSet<ContentId> = old.keys().cloned().collect();
        let mut now = old.clone();
        now.insert(song.clone(), user(FileKind::Audio, "my_song.mp3"));
        let changed =
            |now: &BTreeMap<_, _>, serial| super::changed_ids(&before, Some(&set(&old, 1)), &set(now, serial));
        assert_eq!(changed(&now, 1), BTreeSet::from([song.clone()]));
        assert_eq!(changed(&now, 2), BTreeSet::from([song.clone(), board.clone()]));
        now.insert(logo.clone(), user(FileKind::Image, "b.png"));
        now.remove(&slot);
        assert_eq!(changed(&now, 1), BTreeSet::from([slot.clone(), logo.clone(), song.clone()]));
        assert_eq!(super::changed_ids(&before, None, &set(&now, 1)), BTreeSet::from([slot, logo, song, board]));
    }

    const PNG: [u8; 70] = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21,
        196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240, 31, 0, 5, 0, 1, 255, 137, 153, 61, 29,
        0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    fn wav16(frames: u32) -> Vec<u8> {
        let data = frames * 2;
        let mut v = b"RIFF".to_vec();
        v.extend_from_slice(&(36 + data).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        for x in [16u32, 1 | (1 << 16), 22_050, 44_100, 2 | (16 << 16)] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        v.extend_from_slice(b"data");
        v.extend_from_slice(&data.to_le_bytes());
        v.resize(v.len() + data as usize, 0);
        v
    }

    #[test]
    fn run_time_overrides_mount_beside_the_package_and_note_only_their_changes() {
        use ssx_content::runtime::OverrideFrom;
        use ssx_content::user::FileKind;
        use ssx_content::{ContentId, Layer};
        use std::collections::{BTreeMap, BTreeSet};
        let dir = std::env::temp_dir().join(format!("ssx-assets-rt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pkg = dir.join("rtpkg");
        let user = dir.join("ModFiles");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::create_dir_all(user.join("rtpkg/audio")).unwrap();
        let manifest = "[resource]\nname = \"rtpkg\"\nversion = \"1.0.0\"\napi = 2\n[permissions]\nfiles = [\"audio\"]\n\
                        [add]\n\"texture/own\" = \"own.png\"\n";
        std::fs::write(pkg.join("resource.toml"), manifest).unwrap();
        std::fs::write(pkg.join("own.png"), PNG).unwrap();
        std::fs::write(user.join("rtpkg/audio/song.wav"), wav16(2205)).unwrap();
        let content = super::GameContent::of(&dir.join("no-disc"));
        let source = ssx_content::package::PackageSource::open(&pkg).unwrap();
        content.registry.write().unwrap().mount(Layer::ClientMods, 0, Box::new(source));
        let id = |s: &str| s.parse::<ContentId>().unwrap();
        let (logo, song) = (id("ssx:texture/fe/logo"), id("ssx:music/licensed/145"));
        let mut set = BTreeMap::from([(logo.clone(), OverrideFrom::Own(id("rtpkg:texture/own")))]);
        content.set_run_time_overrides("rtpkg", &set, Some(&user), &BTreeMap::new()).unwrap();
        let from = |i: &ContentId| content.with_registry(|r| r.load(i).map(|l| l.source));
        assert_eq!(from(&logo).unwrap(), "rtpkg (at run time)");
        let g = content.generation();
        set.insert(song.clone(), OverrideFrom::User { kind: FileKind::Audio, file: "song.wav".into() });
        content.set_run_time_overrides("rtpkg", &set, Some(&user), &BTreeMap::new()).unwrap();
        assert_eq!(content.changes_since(g), Some(BTreeSet::from([song.clone()])), "only the song changed");
        let (slot, tint) = (id("ava:movie/fe_background"), OverrideFrom::Generated { name: "tint".into() });
        let picture = |serial, rgba: [u8; 8]| super::Generated {
            serial,
            texture: std::sync::Arc::new(ssx_content::texture::Texture::from_rgba8(2, 1, rgba.to_vec()).unwrap()),
        };
        let red_blue = BTreeMap::from([("tint".to_string(), picture(1, [255, 0, 0, 255, 0, 0, 255, 255]))]);
        set.insert(logo.clone(), tint.clone());
        set.insert(slot.clone(), tint);
        let g = content.generation();
        content.set_run_time_overrides("rtpkg", &set, Some(&user), &red_blue).unwrap();
        assert_eq!(content.changes_since(g), Some(BTreeSet::from([logo.clone(), slot.clone()])));
        let texel = |c: &super::GameContent| {
            let t = c.with_registry(|r| r.load(&logo)).unwrap().asset;
            let t = t.into_value::<ssx_content::texture::Texture>().unwrap();
            (t.width(), t.levels.len(), t.levels[0].images[0][..4].to_vec())
        };
        assert_eq!(texel(&content), (2, 2, vec![255, 0, 0, 255]));
        let (shown, by) = content.slot_picture(&slot).unwrap();
        assert_eq!((shown.width(), by.as_str()), (2, "rtpkg (at run time)"));
        let g = content.generation();
        content.set_run_time_overrides("rtpkg", &set, Some(&user), &red_blue).unwrap();
        assert_eq!(content.changes_since(g), Some(BTreeSet::new()), "the same picture again changes nothing");
        let green = BTreeMap::from([("tint".to_string(), picture(2, [0, 255, 0, 255, 0, 255, 0, 255]))]);
        content.set_run_time_overrides("rtpkg", &set, Some(&user), &green).unwrap();
        assert_eq!(content.changes_since(g), Some(BTreeSet::from([logo.clone(), slot.clone()])));
        assert_eq!(texel(&content).2, vec![0, 255, 0, 255]);
        let missing = content.set_run_time_overrides("rtpkg", &set, Some(&user), &BTreeMap::new()).unwrap_err();
        assert!(missing.contains("rtpkg:generated/tint: no picture"), "{missing}");
        set.remove(&slot);
        set.insert(logo.clone(), OverrideFrom::Own(id("rtpkg:texture/own")));
        content.set_session_policy(Some(ssx_content::policy::ClientMods::None));
        assert!(
            content
                .set_run_time_overrides("rtpkg", &set, Some(&user), &BTreeMap::new())
                .unwrap_err()
                .contains("policy")
        );
        content.set_session_policy(None);
        let g = content.generation();
        content.set_run_time_overrides("rtpkg", &BTreeMap::new(), Some(&user), &BTreeMap::new()).unwrap();
        assert_eq!(content.changes_since(g), Some(BTreeSet::from([logo.clone(), song, slot])));
        assert!(from(&logo).is_err(), "no source provides the logo without the overrides or a disc");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
