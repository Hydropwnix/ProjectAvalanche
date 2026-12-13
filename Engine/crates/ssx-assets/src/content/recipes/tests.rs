use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ssx_content::reads::Reads;
use ssx_content::registry::{Asset, MemorySource};
use ssx_content::texture::resolve::Want;
use ssx_content::{ContentId, Kind, Layer, PackageSource};

use super::{Declared, Rendered};
use crate::content::GameContent;

fn id(s: &str) -> ContentId {
    s.parse().unwrap()
}

const A: &str = "ssx:texture/fe/assets/equipmenticons/a";
const B: &str = "ssx:texture/fe/assets/equipmenticons/b";

struct World {
    dir: PathBuf,
    content: Arc<GameContent>,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn icon() -> Asset {
    Asset::Value(Arc::new(ssx_content::texture::Texture::from_rgba8(2, 2, vec![9; 16]).unwrap()))
}

fn world(tag: &str, png: &[u8]) -> World {
    let dir = std::env::temp_dir().join(format!("ssx-assets-recipes-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let pkg = dir.join("texpkg");
    std::fs::create_dir_all(&pkg).unwrap();
    let manifest =
        "[resource]\nname = \"texpkg\"\nversion = \"1.0.0\"\napi = 2\n[add]\n\"texture/board\" = \"board.png\"\n";
    std::fs::write(pkg.join("resource.toml"), manifest).unwrap();
    std::fs::write(pkg.join("board.png"), png).unwrap();
    let content = GameContent::of(&dir.join("no-disc"));
    let disc = MemorySource::new("disc")
        .with(id(A), icon())
        .with(id(B), icon())
        .with(id("ssx:object/o"), Asset::Bytes(Arc::from(&b"object"[..])));
    let mut r = content.registry.write().unwrap();
    r.mount(Layer::Base, 0, Box::new(disc));
    r.mount(Layer::ClientMods, 0, Box::new(PackageSource::open(&pkg).unwrap()));
    r.mount(Layer::ClientMods, 0, Box::new(MemorySource::new("iconpack")));
    drop(r);
    World { dir, content }
}

fn declared(dir: &Path, body: &str) -> Declared {
    let text = format!("[resource]\nname = \"iconpack\"\nversion = \"1.0.0\"\napi = 2\n\n[override]\n{body}");
    let m = ssx_content::Manifest::parse(&text, Path::new("resource.toml")).unwrap();
    Declared {
        name: "iconpack".into(),
        priority: 0,
        manifest: dir.join("iconpack/resource.toml"),
        overrides: m.overrides.keys().cloned().collect(),
        renders: m.renders,
        positions: m.positions.renders,
    }
}

const PATTERN: &str =
    "\"ssx:texture/fe/assets/equipmenticons/*\".render = { object = \"ssx:object/o\", width = 4, height = 2 }\n";

impl World {
    fn mount(&self, d: Declared) {
        let mut r = self.content.registry.write().unwrap();
        self.content.mount_recipes(&mut r, Layer::ClientMods, None, vec![d], Some(&self.dir.join("app")));
    }

    fn draw(&self, s: &str) -> String {
        let _ = self.content.texture(&id(s), &Want::PLANE);
        self.content.recipes_work();
        self.content.with_registry(|r| r.winner(&id(s)).map(|m| m.name.to_string())).unwrap_or_default()
    }

    fn render_all(&self, fill: u8, reads: &[&str]) -> usize {
        self.render_listing(fill, reads, &[])
    }

    fn render_listing(&self, fill: u8, reads: &[&str], kinds: &[Kind]) -> usize {
        let mut n = 0;
        while let Some(job) = self.content.recipe_job() {
            let rgba = vec![fill; (job.job.width * job.job.height * 4) as usize];
            let ids = reads.iter().map(|s| id(s)).collect();
            let reads = Reads { ids, kinds: kinds.iter().copied().collect(), ..Reads::default() };
            self.content.recipe_rendered(job, Ok(Rendered { rgba, reads }));
            n += 1;
        }
        self.content.recipes_work();
        n
    }
}

#[test]
fn a_kept_render_is_reused_and_a_changed_read_renders_it_again() {
    let w = world("reuse", b"one");
    w.mount(declared(&w.dir, PATTERN));
    assert_eq!(w.content.recipe_counts().targets, 2);
    assert_eq!(w.draw(A), "disc", "while it renders the disc's texture is drawn");
    let g = w.content.generation();
    assert_eq!(w.render_all(7, &["ssx:object/o", "texpkg:texture/board"]), 1, "only the drawn texture renders");
    assert_eq!(w.content.changes_since(g), Some(BTreeSet::from([id(A)])));
    assert_eq!(w.draw(A), "iconpack (rendered)");
    let t = w.content.texture(&id(A), &Want::PLANE).unwrap();
    assert_eq!((t.source.as_str(), t.texture.width(), t.texture.height()), ("iconpack (rendered)", 4, 2));
    w.mount(declared(&w.dir, PATTERN));
    assert_eq!(w.draw(A), "iconpack (rendered)");
    assert_eq!(w.render_all(7, &[]), 0);
    let c = w.content.recipe_counts();
    assert_eq!((c.rendered, c.reused), (1, 1), "{c:?}");
    std::fs::write(w.dir.join("texpkg/board.png"), b"two").unwrap();
    w.mount(declared(&w.dir, PATTERN));
    assert_eq!(w.draw(A), "disc");
    assert_eq!(w.render_all(8, &["ssx:object/o", "texpkg:texture/board"]), 1);
    assert_eq!(w.draw(A), "iconpack (rendered)");
}

#[test]
fn in_a_session_a_change_of_what_a_render_read_renders_it_again() {
    let w = world("follow", b"one");
    w.mount(declared(&w.dir, PATTERN));
    w.draw(A);
    w.draw(B);
    assert_eq!(w.render_all(7, &["ssx:object/o", "texpkg:texture/board"]), 2);
    w.content.note_change(BTreeSet::from([id("ssx:texture/unrelated")]));
    assert!(w.content.recipes_pending());
    w.content.recipes_work();
    assert_eq!(w.render_all(7, &[]), 0);
    let over = w.dir.join("over");
    std::fs::create_dir_all(&over).unwrap();
    let manifest =
        "[resource]\nname = \"over\"\nversion = \"1.0.0\"\napi = 2\n[override]\n\"texpkg:texture/board\" = \"b.png\"\n";
    std::fs::write(over.join("resource.toml"), manifest).unwrap();
    std::fs::write(over.join("b.png"), b"other").unwrap();
    w.content.registry.write().unwrap().mount(Layer::ClientMods, 5, Box::new(PackageSource::open(&over).unwrap()));
    w.content.note_change(BTreeSet::from([id("texpkg:texture/board")]));
    w.content.recipes_work();
    assert_eq!(w.draw(A), "iconpack (rendered)", "the kept picture stays until the new one is kept");
    assert_eq!(w.render_all(9, &["ssx:object/o", "texpkg:texture/board"]), 2);
    let c = w.content.recipe_counts();
    assert_eq!((c.rendered, c.followed), (4, 2), "{c:?}");
    w.content.recipes_work();
    assert_eq!(w.render_all(9, &[]), 0);
}

#[test]
fn a_render_that_draws_a_rendered_texture_is_refused() {
    let w = world("cross", b"one");
    w.mount(declared(&w.dir, PATTERN));
    w.draw(A);
    assert_eq!(w.render_all(1, &["ssx:object/o", B]), 1);
    assert_eq!(w.draw(A), "disc");
    let notices: Vec<String> = w.content.take_notices().into_iter().map(|n| n.text.to_string()).collect();
    let want = format!("its subject draws {B}, a rendered texture; the texture below it is drawn");
    assert!(notices.iter().any(|n| n.contains(&want)), "{notices:#?}");
}

#[test]
fn a_damaged_entry_is_dropped_and_rendered_again() {
    let w = world("damaged", b"one");
    w.mount(declared(&w.dir, PATTERN));
    w.draw(B);
    assert_eq!(w.render_all(3, &["ssx:object/o"]), 1);
    let cache = w.dir.join("app/Cache/Renders");
    let entry = std::fs::read_dir(&cache).unwrap().flatten().next().unwrap().path();
    let mut bytes = std::fs::read(&entry).unwrap();
    let n = bytes.len();
    bytes[n / 2] ^= 0xff;
    std::fs::write(&entry, bytes).unwrap();
    w.mount(declared(&w.dir, PATTERN));
    assert_eq!(w.draw(B), "disc", "a damaged entry is never drawn");
    assert!(!entry.exists(), "and it is deleted");
    let notices: Vec<String> = w.content.take_notices().into_iter().map(|n| n.text.to_string()).collect();
    assert!(notices.iter().any(|n| n.contains("its hash does not match its bytes")), "{notices:?}");
    assert_eq!(w.render_all(3, &["ssx:object/o"]), 1, "rendered again");
}

#[test]
fn a_render_reading_what_states_no_hash_is_drawn_but_not_reused() {
    let w = world("unkept", b"one");
    let mut r = w.content.registry.write().unwrap();
    r.mount(Layer::Server, 0, Box::new(MemorySource::new("session").with(id("ssx:object/o"), icon())));
    drop(r);
    w.mount(declared(&w.dir, PATTERN));
    w.draw(A);
    assert_eq!(w.render_all(1, &["ssx:object/o"]), 1);
    assert_eq!(w.draw(A), "iconpack (rendered)", "drawn this session");
    w.mount(declared(&w.dir, PATTERN));
    w.draw(A);
    assert_eq!(w.render_all(1, &["ssx:object/o"]), 1, "rendered again next start");
    assert_eq!(w.content.recipe_counts().unkept, 2);
}

#[test]
fn the_loader_leaves_out_refused_recipes_with_their_position() {
    let w = world("refused", b"one");
    let body = "\"ssx:texture/fe/assets/nothing/*\".render = { width = 4, height = 2 }\n\
                \"ssx:texture/fe/assets/equipmenticons/a\".render = { object = \"ssx:object/missing\", width = 4, height = 2 }\n\
                \"ssx:texture/fe/gone\".render = { width = 4, height = 2 }\n\
                \"ssx:texture/fe/assets/equipmenticons/b\".render = { item = \"ssx:gear/missing\", width = 4, height = 2 }\n";
    w.mount(declared(&w.dir, body));
    let c = w.content.recipe_counts();
    assert_eq!((c.targets, c.refused), (0, 4), "{c:?}");
    let notices: Vec<String> = w.content.take_notices().into_iter().map(|n| n.text.to_string()).collect();
    for want in [
        "iconpack/resource.toml:7:1: [override] ssx:texture/fe/assets/nothing/*: render: the pattern matches no texture",
        "resource.toml:8:1: [override] ssx:texture/fe/assets/equipmenticons/a: render: ssx:object/missing: no source",
        "resource.toml:9:1: [override] ssx:texture/fe/gone: render: ssx:texture/fe/gone: no source provides it",
        "resource.toml:10:1: [override] ssx:texture/fe/assets/equipmenticons/b: render: ssx:gear/missing: no source",
    ] {
        assert!(notices.iter().any(|n| n.contains(want)), "{want}\n{notices:#?}");
    }
}

#[test]
fn a_package_past_its_override_cap_has_its_recipes_left_out() {
    let w = world("cap", b"one");
    let mut d = declared(&w.dir, PATTERN);
    d.overrides = (0..ssx_content::limits::MAX_ENTRIES).map(|i| id(&format!("ssx:texture/x{i}"))).collect();
    let out = w.content.with_registry(|r| super::expand(r, &d, &|_| false)).recipes;
    let why = out[0].as_ref().unwrap_err();
    assert!(why.contains("16386 textures and files replaced: at most 16384 a package"), "{why}");
}

#[test]
fn a_session_under_presentation_sets_the_client_mods_rendered_textures_aside() {
    let w = world("policy", b"one");
    w.mount(declared(&w.dir, PATTERN));
    w.draw(A);
    w.render_all(5, &["ssx:object/o"]);
    assert_eq!(w.draw(A), "iconpack (rendered)");
    let mount = w.content.mount_session(ssx_content::policy::ClientMods::Presentation, Vec::new());
    assert_eq!(w.draw(A), "disc", "a client mod's view content is off under presentation");
    assert!(
        mount.switched_off.iter().any(|(n, ids)| n == "iconpack" && ids.contains(&id(A))),
        "{:?}",
        mount.switched_off
    );
    w.content.end_session(mount);
    assert_eq!(w.draw(A), "iconpack (rendered)", "back after the session");
}

#[test]
fn a_subject_past_the_view_caps_fails_with_its_numbers_and_the_texture_below_stays() {
    let w = world("caps", b"one");
    w.mount(declared(&w.dir, PATTERN));
    w.draw(A);
    let job = w.content.recipe_job().unwrap();
    let why = "1200000 triangles; a view draws at most 1000000".to_string();
    w.content.recipe_rendered(job, Err(why));
    w.content.recipes_work();
    assert_eq!(w.draw(A), "disc");
    assert_eq!(w.content.recipe_counts().failed, 1);
    let notices: Vec<String> = w.content.take_notices().into_iter().map(|n| n.text.to_string()).collect();
    let want =
        format!("content: {A}: not rendered: 1200000 triangles; a view draws at most 1000000; the texture below");
    assert!(notices.iter().any(|n| n.contains(&want)), "{notices:#?}");
    assert_eq!(w.render_all(1, &[]), 0, "not rendered again in the session");
}

#[test]
fn a_member_of_a_listed_kind_changed_in_its_package_renders_again() {
    let w = world("listed", b"one");
    w.mount(declared(&w.dir, PATTERN));
    w.draw(A);
    assert_eq!(w.render_listing(7, &["ssx:object/o"], &[Kind::Texture]), 1);
    w.draw(B);
    assert_eq!(w.render_listing(7, &["ssx:object/o"], &[Kind::Texture]), 1);
    w.mount(declared(&w.dir, PATTERN));
    w.draw(A);
    w.draw(B);
    assert_eq!(w.render_listing(7, &[], &[]), 0, "both reused");
    std::fs::write(w.dir.join("texpkg/board.png"), b"two").unwrap();
    w.mount(declared(&w.dir, PATTERN));
    w.draw(A);
    w.draw(B);
    assert_eq!(w.render_listing(8, &["ssx:object/o"], &[Kind::Texture]), 2);
    let over = w.dir.join("over");
    std::fs::create_dir_all(&over).unwrap();
    let manifest =
        "[resource]\nname = \"over\"\nversion = \"1.0.0\"\napi = 2\n[override]\n\"texpkg:texture/board\" = \"b.png\"\n";
    std::fs::write(over.join("resource.toml"), manifest).unwrap();
    std::fs::write(over.join("b.png"), b"other").unwrap();
    w.content.registry.write().unwrap().mount(Layer::ClientMods, 5, Box::new(PackageSource::open(&over).unwrap()));
    w.content.note_change(BTreeSet::from([id("texpkg:texture/board")]));
    w.content.recipes_work();
    assert_eq!(w.render_listing(9, &["ssx:object/o"], &[Kind::Texture]), 2);
    assert_eq!(w.content.recipe_counts().followed, 2);
}
