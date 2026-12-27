//! Synthetic movies and an empty library for tests (no game data): the player's own tests and, with the feature
//! `testkit`, the game's (`ssx-ui`). Out of the display list's and the hit rules' tests when the player became a crate
//! of its own (pull request #184).

use std::collections::HashMap;
use std::sync::Arc;

use ssx_formats::gfx::place::PlaceObject;
use ssx_formats::gfx::shape::{DefineShape, FillStyle, Shape, ShapeRecord, Styles};
use ssx_formats::gfx::text::EditText;
use ssx_formats::gfx::types::{Matrix, Rect, Rgba};

use crate::display::TIMELINE_DEPTH_OFFSET;
use crate::fs::PackageOrigin;
use crate::geom::RectF;
use crate::library::{Character, FrameDef, FrameTag, Import, Library, MovieDef, MovieId, TimelineDef};

/// A placement at `depth` (PlaceObject2): character `ch` or none, a move (`mv`), translated by `tx` twips.
pub fn po(depth: u16, ch: Option<u16>, mv: bool, tx: i32) -> PlaceObject {
    PlaceObject {
        version: 2,
        flags: u8::from(mv) | if ch.is_some() { 2 } else { 0 } | 4,
        flags3: 0,
        depth,
        class_name: None,
        character_id: ch,
        matrix: Some(Matrix { tx, ..Matrix::IDENTITY }),
        color_transform: None,
        ratio: None,
        name: None,
        clip_depth: None,
        filters: Vec::new(),
        blend_mode: None,
        cache_as_bitmap: None,
        visible: None,
        background: None,
        clip_actions: None,
    }
}

/// Shape `id`: a red rectangle `w` × `h` twips from the origin.
pub fn rect_shape(id: u16, w: i32, h: i32) -> DefineShape {
    let records = vec![
        ShapeRecord::StyleChange { move_to: Some((0, 0)), fill0: None, fill1: Some(1), line: None, new_styles: None },
        ShapeRecord::Straight { dx: w, dy: 0 },
        ShapeRecord::Straight { dx: 0, dy: h },
        ShapeRecord::Straight { dx: -w, dy: 0 },
        ShapeRecord::Straight { dx: 0, dy: -h },
    ];
    DefineShape {
        version: 3,
        id,
        bounds: Rect { x_min: 0, x_max: w, y_min: 0, y_max: h },
        edge_bounds: None,
        unk_reserved: 0,
        uses_fill_winding_rule: false,
        uses_non_scaling_strokes: false,
        uses_scaling_strokes: false,
        shape: Shape {
            styles: Styles { fills: vec![FillStyle::Solid(Rgba { r: 255, g: 0, b: 0, a: 255 })], lines: Vec::new() },
            records,
        },
    }
}

fn frames(tags: Vec<Vec<FrameTag>>) -> Vec<FrameDef> {
    tags.into_iter().map(|t| FrameDef { tags: t, ..Default::default() }).collect()
}

/// `p` as a frame's tag.
pub fn place(p: PlaceObject) -> FrameTag {
    FrameTag::Place(Arc::new(p))
}

/// A movie: shapes 1, 2; sprite 10 (3 frames, shape 2 moving at depth 1, exported as `Clip`); the root timeline given.
pub fn movie(lib: &mut Library, root: Vec<Vec<FrameTag>>) -> MovieId {
    movie_with(lib, root, HashMap::from([("Clip".to_string(), 10)]), HashMap::new())
}

/// [`movie`] with the exports and imports given.
pub fn movie_with(
    lib: &mut Library,
    root: Vec<Vec<FrameTag>>,
    exports: HashMap<String, u16>,
    imports: HashMap<u16, Import>,
) -> MovieId {
    let id = lib.movies().len();
    let mut chars = HashMap::new();
    chars.insert(1, Character::Shape(Arc::new(rect_shape(1, 200, 200))));
    chars.insert(2, Character::Shape(Arc::new(rect_shape(2, 100, 100))));
    let sprite = frames(vec![
        vec![place(po(1, Some(2), false, 0))],
        vec![place(po(1, None, true, 20))],
        vec![place(po(1, None, true, 40))],
    ]);
    let mut sprite_frames = sprite;
    sprite_frames[0].labels.push("Intro".into());
    sprite_frames[2].labels.push("Out".into());
    chars.insert(10, Character::Sprite(Arc::new(TimelineDef { movie: id, id: 10, frames: sprite_frames })));
    lib.insert_movie(MovieDef {
        path: format!("test{id}.gfx"),
        dir: String::new(),
        version: 8,
        frame_rate: 30.0,
        stage: RectF::new(0.0, 0.0, 25600.0, 14400.0),
        background: None,
        swf_name: "Test".into(),
        root: Arc::new(TimelineDef { movie: id, id: 0, frames: frames(root) }),
        chars,
        exports,
        imports,
        scaling_grids: HashMap::new(),
    })
}

/// A library without files.
pub fn empty_lib() -> Library {
    struct NoFiles;
    impl crate::fs::FileSource for NoFiles {
        fn read(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
        fn exists(&self, _: &str) -> bool {
            false
        }
        fn list(&self, _: &str, _: &str) -> Vec<String> {
            Vec::new()
        }
        fn image(&self, path: &str) -> anyhow::Result<crate::image::ImageData> {
            anyhow::bail!("{path}: no files")
        }
    }
    Library::new(Box::new(NoFiles))
}

/// The AS2 depth of timeline depth `d`.
pub fn depth(d: u16) -> i32 {
    i32::from(d) + TIMELINE_DEPTH_OFFSET
}

/// A movie whose root places an edit text (id 3: `x −40…4000`, `y −40…800` twips, read-only, not wrapped, "Hi") at
/// depth 1, translated by (1000, 500).
pub fn text_movie(lib: &mut Library) -> MovieId {
    text_movie_from(lib, None)
}

/// [`text_movie`] as a package's movie (`origin`) or the disc's (`None`).
pub fn text_movie_from(lib: &mut Library, origin: Option<PackageOrigin>) -> MovieId {
    let id = lib.movies().len();
    let field = EditText {
        id: 3,
        bounds: Rect { x_min: -40, x_max: 4000, y_min: -40, y_max: 800 },
        flags1: 0x80 | EditText::READ_ONLY,
        flags2: 0,
        font_id: None,
        font_class: None,
        font_height: Some(400),
        color: None,
        max_length: None,
        layout: None,
        variable_name: String::new(),
        initial_text: Some("Hi".into()),
    };
    let mut chars = HashMap::new();
    chars.insert(3, Character::EditText(Arc::new(field)));
    let mut at = po(1, Some(3), false, 1000);
    at.matrix = Some(Matrix { tx: 1000, ty: 500, ..Matrix::IDENTITY });
    let movie = MovieDef {
        path: format!("test{id}.gfx"),
        dir: String::new(),
        version: 8,
        frame_rate: 30.0,
        stage: RectF::new(0.0, 0.0, 25600.0, 14400.0),
        background: None,
        swf_name: "Test".into(),
        root: Arc::new(TimelineDef { movie: id, id: 0, frames: frames(vec![vec![place(at)]]) }),
        chars,
        exports: HashMap::new(),
        imports: HashMap::new(),
        scaling_grids: HashMap::new(),
    };
    lib.insert_movie_from(movie, origin)
}

/// Shape 1: 10 × 10 px at the origin; shape 2: a right triangle 20 × 20 px (its lower left half); sprite 20: shape 1;
/// sprite 21: shape 2; sprite 22: shape 1 with a 9-slice grid.
pub fn hit_movie(lib: &mut Library, root: Vec<PlaceObject>) -> MovieId {
    hit_movie_from(lib, root, None)
}

/// [`hit_movie`] as a package's movie (`origin`) or the disc's (`None`).
pub fn hit_movie_from(lib: &mut Library, root: Vec<PlaceObject>, origin: Option<PackageOrigin>) -> MovieId {
    let id = lib.movies().len();
    let mut chars = HashMap::new();
    chars.insert(1, Character::Shape(Arc::new(rect_shape(1, 200, 200))));
    let mut tri: DefineShape = rect_shape(2, 400, 400);
    tri.shape.records = vec![
        ShapeRecord::StyleChange { move_to: Some((0, 0)), fill0: None, fill1: Some(1), line: None, new_styles: None },
        ShapeRecord::Straight { dx: 0, dy: 400 },
        ShapeRecord::Straight { dx: 400, dy: 0 },
        ShapeRecord::Straight { dx: -400, dy: -400 },
    ];
    tri.bounds = Rect { x_min: 0, x_max: 400, y_min: 0, y_max: 400 };
    chars.insert(2, Character::Shape(Arc::new(tri)));
    for (sprite, shape) in [(20u16, 1u16), (21, 2), (22, 1)] {
        let frames = vec![FrameDef {
            tags: vec![FrameTag::Place(Arc::new(po(1, Some(shape), false, 0)))],
            ..Default::default()
        }];
        chars.insert(sprite, Character::Sprite(Arc::new(TimelineDef { movie: id, id: sprite, frames })));
    }
    let mut scaling_grids = HashMap::new();
    scaling_grids.insert(22, RectF::new(40.0, 40.0, 160.0, 160.0));
    let tags = root.into_iter().map(|p| FrameTag::Place(Arc::new(p))).collect();
    let movie = MovieDef {
        path: format!("hit{id}.gfx"),
        dir: String::new(),
        version: 8,
        frame_rate: 30.0,
        stage: RectF::new(0.0, 0.0, 25600.0, 14400.0),
        background: None,
        swf_name: "Hit".into(),
        root: Arc::new(TimelineDef { movie: id, id: 0, frames: vec![FrameDef { tags, ..Default::default() }] }),
        chars,
        exports: HashMap::new(),
        imports: HashMap::new(),
        scaling_grids,
    };
    lib.insert_movie_from(movie, origin)
}

/// A placement of `ch` at `depth`, named, at (x, y) px scaled by `s`.
pub fn at(depth: u16, ch: u16, name: &str, x: i32, y: i32, s: f32) -> PlaceObject {
    let mut p = po(depth, Some(ch), false, x * 20);
    p.matrix = Some(Matrix { a: s, d: s, tx: x * 20, ty: y * 20, ..Matrix::IDENTITY });
    p.name = Some(name.into());
    p.flags |= 0x20;
    p
}
