use std::collections::HashMap;

use ssx_content::ui::write::{Tags, movie};

use super::{ClipKind, FOCUS, Segment, parse_path, read, roots};
use crate::avm1::Vm;
use crate::display::Player;
use crate::fs::FileSource;
use crate::library::Library;

struct Files(HashMap<String, Vec<u8>>);

impl FileSource for Files {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(path).cloned()
    }
    fn exists(&self, path: &str) -> bool {
        self.0.contains_key(path)
    }
    fn list(&self, _: &str, _: &str) -> Vec<String> {
        Vec::new()
    }
    fn image(&self, path: &str) -> anyhow::Result<crate::image::ImageData> {
        anyhow::bail!("{path}: no images")
    }
}

#[test]
fn paths_are_parsed_within_their_caps() {
    assert_eq!(parse_path(""), Ok(Vec::new()));
    let p = parse_path(&format!("mcRoot.mcMenu.{FOCUS}.mcFrame")).expect("a path");
    assert_eq!(p[2], Segment::Focus);
    assert_eq!(p[3], Segment::Name("mcFrame".into()));
    assert!(parse_path(FOCUS).is_err());
    assert!(parse_path("a..b").is_err());
    assert!(parse_path(&"a.".repeat(20)).is_err());
    assert!(parse_path(&"x".repeat(300)).is_err());
}

fn panel_movie() -> Vec<u8> {
    let mut inner = Tags::new();
    inner.place(1, 1, Some("mcBox"), 200, 400).show_frame();
    let mut t = Tags::new();
    t.rect_shape(1, 4000, 1600, [255, 0, 0, 255]);
    t.sprite(2, &inner);
    t.place(1, 2, Some("mcPanel"), 2000, 1000);
    t.show_frame();
    movie(8, 1280, 720, 30, &t, false)
}

#[test]
fn an_anchor_is_the_clips_drawn_rectangle_on_the_stage() {
    let mut files = HashMap::new();
    files.insert("data/common/fe/views/panel.gfx".to_string(), panel_movie());
    let mut lib = Library::new(Box::new(Files(files)));
    let (mut player, mut vm) = (Player::new(), Vm::new());
    let m = lib.load_movie("views/panel.gfx").expect("the movie loads");
    vm.load_level(&mut lib, &mut player, m, 0);
    let id = "ssx:ui/views/panel".parse().expect("an id");
    assert_eq!(super::movie_of(&lib, &id), Some(m));
    let root = *roots(&player, m).first().expect("its root");
    let mut cx = vm.ctx(&mut lib, &mut player);
    let a = read(&mut cx, root, &parse_path("mcPanel.mcBox").expect("a path")).expect("the anchor");
    assert_eq!(a.stage, [110.0, 70.0, 200.0, 80.0]);
    assert!(a.visible);
    assert_eq!(a.alpha, 1.0);
    assert_eq!(a.kind, ClipKind::Shape);
    let panel = read(&mut cx, root, &parse_path("mcPanel").expect("a path")).expect("the panel");
    assert_eq!(panel.kind, ClipKind::Clip);
    let err = read(&mut cx, root, &parse_path("mcPanel.mcNone").expect("a path")).expect_err("no such clip");
    assert!(err.contains("no clip mcNone in mcPanel"), "{err}");
    let err = read(&mut cx, root, &parse_path(&format!("mcPanel.{FOCUS}")).expect("a path")).expect_err("no list");
    assert!(err.contains("no list or grid"), "{err}");
    let listed = super::clips::list(&mut cx, root, 100);
    let paths: Vec<&str> = listed.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["mcPanel", "mcPanel.mcBox"]);
}

#[test]
fn an_anchor_in_a_placed_hud_part_is_where_it_is_drawn() {
    let mut files = HashMap::new();
    files.insert("data/common/fe/views/panel.gfx".to_string(), panel_movie());
    let mut lib = Library::new(Box::new(Files(files)));
    let (mut player, mut vm) = (Player::new(), Vm::new());
    let m = lib.load_movie("views/panel.gfx").expect("the movie loads");
    vm.load_level(&mut lib, &mut player, m, 0);
    let root = *roots(&player, m).first().expect("its root");
    let mut cx = vm.ctx(&mut lib, &mut player);
    let panel = read(&mut cx, root, &parse_path("mcPanel").expect("a path")).expect("the panel");
    let id = cx.player.child_by_name(root, "mcPanel", true).expect("the panel's clip");
    let placed = crate::display::HudPlaced {
        offset: [30.0, -40.0],
        alpha: 0.4,
        scale: 2.0,
        pivot: [110.0, 70.0],
        example: false,
    };
    cx.player.hud_placements.insert(id, placed);
    let a = read(&mut cx, root, &parse_path("mcPanel.mcBox").expect("a path")).expect("the anchor");
    assert_eq!(a.stage, [140.0, 30.0, 400.0, 160.0]);
    assert!((a.alpha - 0.4).abs() < 1e-6, "{}", a.alpha);
    cx.player.hud_placements.clear();
    let back = read(&mut cx, root, &parse_path("mcPanel").expect("a path")).expect("the panel");
    assert_eq!((back.stage, back.alpha), (panel.stage, panel.alpha));
}
