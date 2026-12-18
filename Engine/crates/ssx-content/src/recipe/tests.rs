use std::path::Path;

use super::cache::{self, Entry, RenderCache};
use super::*;
use crate::live::view::{ClipMode, ViewSpec, Worn};
use crate::manifest::Manifest;
use crate::reads::Reads;
use crate::test_dir::TestDir;
use crate::{ContentHash, Source};

fn id(s: &str) -> ContentId {
    s.parse().unwrap()
}

fn table(text: &str) -> toml::Table {
    toml::from_str(text).unwrap()
}

const ICONS: &str = "ssx:texture/fe/assets/equipmenticons/*";

fn manifest(api: u32, body: &str) -> Result<Manifest, String> {
    let text = format!("[resource]\nname = \"iconpack\"\nversion = \"1.0.0\"\napi = {api}\n\n{body}");
    Manifest::parse(&text, Path::new("resource.toml")).map_err(|e| {
        e.diagnostics.iter().map(|d| format!("{}:{}: {}", d.line, d.column, d.message)).collect::<Vec<_>>().join("\n")
    })
}

#[test]
fn a_pattern_recipe_pictures_each_texture_s_own_look() {
    let m = manifest(
        2,
        "[override]\n\"ssx:texture/fe/assets/equipmenticons/*\".render = { wearer = \"ssx:character/elise\", \
         lighting = \"ssx:lighting/default_lighting\", camera = { yaw = 30, pitch = 10 }, width = 84, height = 48 }\n\
         \"ssx:texture/boards/elise_default_d\" = \"textures/neon.png\"\n",
    )
    .unwrap();
    assert_eq!(m.renders.len(), 1);
    assert_eq!(m.positions.renders, [(7, 1)]);
    assert_eq!(m.overrides.len(), 1, "a file override stays an override beside the recipe");
    let r = &m.renders[0];
    assert_eq!(r.subject, RecipeSubject::Pictured { wearer: Some(id("ssx:character/elise")) });
    assert_eq!((r.width, r.height, r.orbit.yaw, r.orbit.pitch), (84, 48, 30.0, 10.0));
    let mut budget = crate::glob::Budget(10_000);
    assert!(r.target.matches(&id("ssx:texture/fe/assets/equipmenticons/moby_bottom_15"), &mut budget).unwrap());
    assert!(!r.target.matches(&id("ssx:texture/fe/assets/equipmenticons/sub/x"), &mut budget).unwrap());
    assert!(!r.target.matches(&id("other:texture/fe/assets/equipmenticons/x"), &mut budget).unwrap());
}

#[test]
fn recipes_keep_the_order_of_the_file() {
    let m = manifest(
        2,
        "[override.\"ssx:texture/fe/assets/equipmenticons/custom_*_board_*\".render]\ncamera = { pitch = 89 }\n\
         width = 84\nheight = 48\n\n[override.\"ssx:texture/fe/assets/equipmenticons/*\".render]\nwidth = 84\n\
         height = 48\n",
    )
    .unwrap();
    let pitches: Vec<f32> = m.renders.iter().map(|r| r.orbit.pitch).collect();
    assert_eq!(pitches, [89.0, 0.0]);
    let lines: Vec<usize> = m.positions.renders.iter().map(|&(line, _)| line).collect();
    assert_eq!(lines, [6, 11]);
}

#[test]
fn a_named_subject_is_composed_by_the_view_rules() {
    let r = parse(
        "ssx:texture/fe/assets/riderportraitslarge/locked/elise",
        &table(
            "rider = \"ssx:character/elise\"\nboard = \"ssx:board/board_elise_default\"\nanim = \"ssx:anim/x\"\n\
                hold = 1.5\nwidth = 88\nheight = 256",
        ),
    )
    .unwrap();
    let RecipeSubject::Named(Subject::Rider { rider, items }) = &r.subject else { panic!("{r:?}") };
    assert_eq!(
        (rider, items.as_slice()),
        (&id("ssx:character/elise"), &[Worn::Content(id("ssx:board/board_elise_default"))][..])
    );
    assert_eq!(r.clip.as_ref().map(|c| c.mode), Some(ClipMode::Hold { seconds: 1.5 }));
    let still = parse(
        "ssx:texture/fe/x",
        &table("rider = \"ssx:character/elise\"\nanim = \"ssx:anim/x\"\nwidth = 8\nheight = 8"),
    )
    .unwrap();
    assert_eq!(still.clip.map(|c| c.mode), Some(ClipMode::Hold { seconds: 0.0 }), "a picture is a still");
}

#[test]
fn every_refusal_names_its_reason() {
    let t = "ssx:texture/x";
    for (key, body, want) in [
        (t, "width = 84\nheight = 48\nitem = \"ssx:model/x\"", "item: ssx:model/x is not a gear or board id"),
        (t, "width = 84\nheight = 48\nrider = \"ssx:gear/x\"", "rider: ssx:gear/x is not a character id"),
        (t, "width = 1025\nheight = 48", "width: 1025 pixels (1 to 1024 a side)"),
        (t, "width = 84\nheight = 0", "height: 0 pixels (1 to 1024 a side)"),
        (t, "width = 84", "no height (1 to 1024 pixels)"),
        (t, "width = 84\nheight = 48\ncolour = 1", "unknown key \"colour\""),
        (t, "width = 84\nheight = 48\nmaterial = \"ssx:material/m\"", "material goes with a model"),
        (t, "width = 84\nheight = 48\nsuit = \"ssx:gear/s\"", "suit, board and gear dress a rider (without an item)"),
        (t, "width = 84\nheight = 48\nhold = 1", "hold goes with an anim"),
        (t, "width = 84\nheight = 48\nitem = \"ssx:gear/g\"\nwearer = \"ssx:character/elise\"", "wearer goes with"),
        (t, "width = 84\nheight = 48\nitem = \"pkg:item/mine\"", "is a run-time item"),
        (t, "width = 84\nheight = 48\nitem = \"ssx:item/1234\"", "is a generated item"),
        (t, "width = 84\nheight = 48\ncamera = { pitch = 90 }", "the pitch 90° is beyond ±89°"),
        (t, "width = 84\nheight = 48\nobject = \"ssx:object/o\"\nanim = \"ssx:anim/a\"", "only a rider or an item"),
        ("ssx:model/x", "width = 84\nheight = 48", "replaces a texture, not a model"),
        ("ssx:model/*", "width = 84\nheight = 48", "a pattern is `<namespace>:texture/<path pattern>`"),
        ("ssx:texture/a/[", "width = 84\nheight = 48", "an empty or unclosed `[` set"),
    ] {
        let e = parse(key, &table(body)).unwrap_err();
        assert!(e.contains(want), "{key} {body:?}: {e}");
    }
}

#[test]
fn the_manifest_refuses_misplaced_recipes_with_their_position() {
    let r = "{ render = { width = 84, height = 48 } }";
    for (api, body, want) in [
        (
            1,
            format!("[override]\n\"{ICONS}\" = {r}\n"),
            "7:1: [override] \"ssx:texture/fe/assets/equipmenticons/*\": render: a declaration of API level 2",
        ),
        (2, format!("[add]\n\"texture/x\" = {r}\n"), "7:15: [add] \"texture/x\": render: a rendered picture replaces"),
        (
            2,
            "[override]\n\"iconpack:texture/x\".render = { width = 8, height = 8 }\n".to_string(),
            "7:1: [override] \"iconpack:texture/x\": render: the package's own textures",
        ),
        (
            2,
            "[override]\n\"ssx:texture/x\" = { render = { width = 8, height = 8 }, diffuse = \"a.png\" }\n".to_string(),
            "render is a table of its own",
        ),
        (2, "[override]\n\"ssx:texture/x\".render = { width = 8, height = 2000 }\n".to_string(), "height: 2000 pixels"),
    ] {
        let e = manifest(api, &body).unwrap_err();
        assert!(e.contains(want), "{body}: {e}");
    }
}

fn job(target: &str, width: u32) -> Job {
    let spec = ViewSpec {
        subject: Subject::Look { look: 0x1234, rider: None },
        clip: None,
        lighting: None,
        orbit: Default::default(),
    };
    Job { package: "iconpack".into(), target: id(target), spec, width, height: 48 }
}

#[test]
fn the_cache_key_changes_with_every_input() {
    let (renderer, data) = (ContentHash::of(b"exe"), ContentHash::of(b"data"));
    let base = cache::key(&job("ssx:texture/a", 84).key_bytes(), &renderer, &data);
    let mut other = job("ssx:texture/a", 84);
    other.spec.orbit.yaw = 1.0;
    let mut wearer = job("ssx:texture/a", 84);
    wearer.spec.subject = Subject::Look { look: 0x1234, rider: Some(id("ssx:character/elise")) };
    let mut lit = job("ssx:texture/a", 84);
    lit.spec.lighting = Some(id("ssx:lighting/default_lighting"));
    for (what, k) in [
        ("target", cache::key(&job("ssx:texture/b", 84).key_bytes(), &renderer, &data)),
        ("size", cache::key(&job("ssx:texture/a", 85).key_bytes(), &renderer, &data)),
        ("camera", cache::key(&other.key_bytes(), &renderer, &data)),
        ("wearer", cache::key(&wearer.key_bytes(), &renderer, &data)),
        ("lighting", cache::key(&lit.key_bytes(), &renderer, &data)),
        ("renderer", cache::key(&job("ssx:texture/a", 84).key_bytes(), &ContentHash::of(b"exe2"), &data)),
        ("data folder", cache::key(&job("ssx:texture/a", 84).key_bytes(), &renderer, &ContentHash::of(b"d2"))),
    ] {
        assert_ne!(k, base, "{what}");
    }
    assert_eq!(cache::key(&job("ssx:texture/a", 84).key_bytes(), &renderer, &data), base, "stable");
}

fn entry(key: [u8; 32], fill: u8, (w, h): (u32, u32)) -> Entry {
    let mut reads = Reads::default();
    reads.ids.insert(id("ssx:texture/boards/x"));
    reads.kinds.insert(Kind::Gear);
    let rgba = vec![fill; (w * h * 4) as usize];
    Entry { key, width: w, height: h, reads, signature: ContentHash::of(&[fill]), rgba }
}

#[test]
fn entries_round_trip_and_damaged_ones_are_refused_and_deleted() {
    let dir = TestDir::new("recipe-cache");
    let c = RenderCache { dir: dir.0.join("Renders"), bound: cache::MAX_BYTES };
    let e = entry([7; 32], 9, (84, 48));
    assert_eq!(c.read(&e.key, 84, 48).unwrap(), None);
    c.write(&e).unwrap();
    assert_eq!(c.read(&e.key, 84, 48).unwrap().as_ref(), Some(&e));
    assert!(c.read(&e.key, 84, 49).unwrap_err().contains("84 x 48 pixels, not 84 x 49"));
    c.write(&e).unwrap();
    std::fs::copy(c.path(&e.key), c.path(&[8; 32])).unwrap();
    assert!(c.read(&[8; 32], 84, 48).unwrap_err().contains("it holds another key"));
    let mut bytes = std::fs::read(c.path(&e.key)).unwrap();
    bytes[200] ^= 1;
    std::fs::write(c.path(&e.key), &bytes).unwrap();
    let why = c.read(&e.key, 84, 48).unwrap_err();
    assert!(why.contains("its hash does not match its bytes") && why.ends_with("deleted"), "{why}");
    assert!(!c.path(&e.key).exists(), "a damaged entry is deleted, so it renders again");
    assert_eq!(c.read(&e.key, 84, 48).unwrap(), None);
}

#[test]
fn the_folder_is_pruned_to_its_bound_oldest_first() {
    let dir = TestDir::new("recipe-prune");
    let one = cache::encode(&entry([0; 32], 0, (16, 16))).unwrap().len() as u64;
    let c = RenderCache { dir: dir.0.join("Renders"), bound: one * 3 };
    let t0 = std::time::SystemTime::now() - std::time::Duration::from_secs(1000);
    for i in 0..3u8 {
        assert_eq!(c.write(&entry([i; 32], i, (16, 16))).unwrap().files, 0);
        let f = std::fs::OpenOptions::new().write(true).open(c.path(&[i; 32])).unwrap();
        f.set_modified(t0 + std::time::Duration::from_secs(u64::from(i) * 10)).unwrap();
    }
    c.touch(&[0; 32]);
    let p = c.write(&entry([3; 32], 3, (16, 16))).unwrap();
    assert_eq!((p.files, p.bytes, p.kept), (1, one, one * 3));
    assert!(!c.path(&[1; 32]).exists(), "the least recently used goes first");
    for i in [0u8, 2, 3] {
        assert!(c.path(&[i; 32]).exists(), "{i}");
    }
}

#[test]
fn a_link_or_a_folder_in_an_entrys_place_is_left_alone() {
    let dir = TestDir::new("recipe-not-plain");
    let c = RenderCache { dir: dir.0.join("Renders"), bound: cache::MAX_BYTES };
    std::fs::create_dir_all(&c.dir).unwrap();
    let modified = |p: &std::path::Path| std::fs::symlink_metadata(p).unwrap().modified().unwrap();
    std::fs::create_dir(c.path(&[1; 32])).unwrap();
    let folder = modified(&c.path(&[1; 32]));
    c.touch(&[1; 32]);
    assert_eq!(modified(&c.path(&[1; 32])), folder);
    assert_eq!(c.read(&[1; 32], 16, 16).unwrap(), None);
    #[cfg(unix)]
    {
        let outside = dir.0.join("outside");
        std::fs::write(&outside, b"not the cache's").unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        std::fs::OpenOptions::new().write(true).open(&outside).unwrap().set_modified(old).unwrap();
        std::os::unix::fs::symlink(&outside, c.path(&[2; 32])).unwrap();
        c.touch(&[2; 32]);
        assert_eq!(modified(&outside), old, "the link's target keeps its time");
        assert_eq!(c.read(&[2; 32], 16, 16).unwrap(), None);
    }
}

#[test]
fn the_source_draws_only_verified_entries() {
    let dir = TestDir::new("recipe-source");
    let c = RenderCache { dir: dir.0.join("Renders"), bound: cache::MAX_BYTES };
    let e = entry([5; 32], 200, (4, 2));
    c.write(&e).unwrap();
    let target = id("ssx:texture/fe/assets/equipmenticons/a");
    let ready = source::Ready { key: e.key, width: 4, height: 2, signature: e.signature };
    let s = RecipeSource::new("iconpack", c.clone(), [(target.clone(), ready)].into());
    assert!(s.has(&target) && s.content_signature(&target).is_some());
    let t = s.load(&target).unwrap().into_value::<crate::texture::Texture>().unwrap();
    assert_eq!((t.width(), t.height()), (4, 2));
    std::fs::write(c.path(&e.key), b"damaged").unwrap();
    assert!(s.load(&target).is_err(), "a damaged entry is never drawn");
}
