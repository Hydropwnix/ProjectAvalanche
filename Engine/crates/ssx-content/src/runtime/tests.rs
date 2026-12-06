use std::collections::BTreeMap;

use super::*;
use crate::registry::{Layer, MemorySource, Registry};
use crate::test_dir::{TestDir, png_rgba};
use crate::{Entry, Manifest};

fn id(s: &str) -> ContentId {
    s.parse().unwrap()
}

fn wav16(frames: usize) -> Vec<u8> {
    let data = frames as u32 * 2;
    let mut v = Vec::new();
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    for x in [16u32, 1 | (1 << 16), 22_050, 44_100, 2 | (16 << 16)] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data.to_le_bytes());
    v.extend(std::iter::repeat_n(0u8, frames * 2));
    v
}

const MANIFEST: &str = "[resource]\nname = \"bgpack\"\nversion = \"1.0.0\"\napi = 2\n[permissions]\nfiles = [\"image\", \"audio\"]\n[add]\n\"texture/own\" = \"own.png\"\n[override]\n\"ssx:texture/fe/static\" = \"own.png\"\n";

#[test]
fn run_time_overrides_read_own_ids_and_user_files() {
    let pkg = TestDir::new("rt-pkg");
    pkg.write("resource.toml", MANIFEST);
    pkg.write_bytes("own.png", &png_rgba(2, 2, [255, 0, 0, 255]));
    let user = TestDir::new("rt-user");
    user.write_bytes("image/sunset.png", &png_rgba(4, 2, [0, 0, 255, 255]));
    user.write_bytes("audio/song.wav", &wav16(2205));
    let base = PackageSource::open(&pkg.0).unwrap();
    let manifest: Manifest = base.manifest.clone();
    let rock = id("ssx:texture/worlds/textures/rock_02");
    let logo = id("ssx:texture/fe/logo");
    let song = id("ssx:music/licensed/test_song");
    let slot = id("ava:movie/fe_background");
    let own_entry = base.manifest.entry(&id("bgpack:texture/own")).unwrap().clone();
    let own = PackageSource::open(&pkg.0).unwrap().for_overrides(BTreeMap::from([(rock.clone(), own_entry)]));
    let picture = slot_picture_id(&slot).unwrap();
    let user = PackageSource::over_folder(
        &manifest,
        &user.0,
        BTreeMap::from([
            (logo.clone(), Entry::File("image/sunset.png".into())),
            (song.clone(), Entry::File("audio/song.wav".into())),
            (picture, Entry::File("image/sunset.png".into())),
        ]),
    )
    .unwrap();
    let rt = RunTimeSource::new("bgpack", Some(own), Some(user), &[(slot.clone(), Provider::User)]);
    assert_eq!(rt.name(), "bgpack (at run time)");
    let mut r = Registry::new();
    r.mount(
        Layer::Base,
        0,
        Box::new(MemorySource::new("ssx").with(rock.clone(), Asset::Bytes(Arc::from(&b"disc"[..])))),
    );
    r.mount(Layer::ClientMods, 0, Box::new(base));
    assert!(r.mount_beside(Layer::ClientMods, "bgpack", Box::new(rt)));
    let texture = |id: &ContentId| match r.load(id).unwrap().asset {
        Asset::Value(v) => v.downcast::<crate::texture::Texture>().unwrap(),
        other => panic!("{id}: {other:?}"),
    };
    let t = texture(&rock);
    assert_eq!((t.levels[0].width, &t.levels[0].images[0][..4]), (2, &[255, 0, 0, 255][..]), "the package's own id");
    let t = texture(&logo);
    assert_eq!((t.levels[0].width, &t.levels[0].images[0][..4]), (4, &[0, 0, 255, 255][..]), "the player's file");
    assert_eq!(r.load(&rock).unwrap().source, "bgpack (at run time)");
    let probe = r.providers(&song).next().unwrap().1.audio_probe(&song).unwrap().unwrap();
    assert_eq!(probe[0].1.rate, 22_050);
    match r.load(&slot).unwrap().asset {
        Asset::Value(v) => assert_eq!(v.downcast::<SlotPicture>().unwrap().texture.levels[0].width, 4),
        other => panic!("{other:?}"),
    }
    let (_, src) = r.providers(&slot).next().unwrap();
    assert!(src.movie_file(&slot).is_none(), "a picture is no movie file");
    assert!(!r.has(&id("ava:texture/movie_slots/fe_background")), "the slot's picture id is the source's own");
    let own = r.load(&id("ssx:texture/fe/static")).unwrap().source;
    assert_eq!(own, "bgpack", "the package's own [override] is not the run-time source's");
    let mut listed = r.list_above(Layer::Base, Kind::Texture);
    listed.sort();
    assert_eq!(listed, [id("bgpack:texture/own"), logo, id("ssx:texture/fe/static"), rock]);
}
