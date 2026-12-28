//! The Scaleform player in Bevy (`Docs/research/ui.md` §5.5): `ssx_ui` runs in the main world and each frame's
//! render list is flattened into a [`UiFrame`]; [`gpu`] draws it after the tone map, [`globe`] the front end's globe
//! under the UI, [`fade`] the screen fade over it.

pub mod fade;
pub mod globe;
pub mod gpu;
pub mod intro;
pub mod movie;

use std::collections::HashMap;
use std::sync::Arc;

use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use ssx_config::port_options::UiAntiAliasing;
use ssx_gfx::display::{BlendMode, Player};
use ssx_gfx::geom::Mat2d;
use ssx_gfx::glyph::GlyphAtlas;
use ssx_gfx::image::ImageData;
use ssx_gfx::library::{ImageId, Library};
use ssx_gfx::render::{Command, DrawItem, RenderList, Renderer, ScaleMode};
use ssx_gfx::shape::{GradientKind, GradientPaint, Paint};

use ssx_bevy_core::frame_task::FrameTask;

/// Rows of the per-frame gradient ramp atlas (256 texels each).
pub const GRADIENT_ROWS: usize = 256;
/// Floats per draw record (eight vec4, `Draw` in ui_fill.wgsl).
pub const DRAW_FLOATS: usize = 32;

/// The UI's pass in the [`UiCamera`]'s `Core2d` schedule (after the tone map; the globe orders itself before it) or
/// `Core3d` schedule (after the post-processing and Bevy's UI; the screen fade orders itself after it).
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiPassSystems;

/// Marks the camera the UI is drawn over: the front end's and a scaled level's 2-D camera, a level's 3-D camera at
/// its screen's resolution (`shell::game_mode::display::scene_scale`).
#[derive(Component, Clone, Copy, Default, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct UiCamera;

/// The anti-aliasing of the UI's shapes: the level the player asks for, drawn as the card has it ([`gpu::offered`]).
/// Set before [`UiPlugin`] for the start, then at any time.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, ExtractResource)]
#[extract_app(RenderApp)]
pub struct UiEdges(pub UiAntiAliasing);

/// The player: library, display tree, the ActionScript VM and the render-list builder.
pub struct UiSceneState {
    pub lib: Library,
    pub player: Player,
    /// Runs the scripts: the timelines then advance through the VM.
    pub vm: Option<ssx_gfx::avm1::Vm>,
    pub renderer: Renderer,
    pub playing: bool,
    pub scale_mode: ScaleMode,
    /// Clear to this straight RGB (gamma) instead of drawing over the scene.
    pub clear: Option<[f32; 3]>,
    /// The UI is not drawn while the movie manager holds a movie (0x8237E650, 0x823F93F8); its timelines still advance.
    pub hidden: bool,
    /// The window is hidden (`game_mode::hidden_frame`): no render list is built; the timelines still advance.
    pub window_hidden: bool,
    /// CPU time of the last tick + render list + flattening.
    pub last_cpu: std::time::Duration,
    glyph_atlas: Option<Arc<GlyphAtlas>>,
    /// Which bitmaps are opaque (the stage cover test, `RenderList::covers_stage`).
    opaque: ssx_gfx::render::cover::OpaqueBitmaps,
    /// The UI's stacks made anew ([`UiSceneState::new_stack`]); the frame carries it to the GPU's images.
    stack: u64,
}

impl UiSceneState {
    pub fn new(lib: Library, player: Player) -> Self {
        UiSceneState {
            lib,
            player,
            vm: None,
            renderer: Renderer::new(),
            playing: false,
            scale_mode: ScaleMode::NoBorder,
            clear: None,
            hidden: false,
            window_hidden: false,
            last_cpu: std::time::Duration::ZERO,
            glyph_atlas: None,
            opaque: Default::default(),
            stack: 0,
        }
    }

    /// The UI's stack made anew over `lib` (a framework movie of a package stopped: `ssx_ui::game::GameUi::reboot`,
    /// which then makes the VM anew and empties the player): the library replaced, and with it what is kept by its
    /// ids — the renderer's meshes, glyphs and overlay texts, the opaque bitmaps, the frame's glyph texture, the GPU's
    /// images ([`UiFrame::stack`]). The new glyph texture's generation goes on from the old one's, so the GPU takes
    /// it; the renderer's switch `no_filters` is kept.
    pub fn new_stack(&mut self, lib: Library) {
        self.lib = lib;
        let generation = self.renderer.glyphs.atlas.generation + 1;
        let no_filters = self.renderer.no_filters;
        self.renderer = Renderer::new();
        self.renderer.glyphs.atlas.generation = generation;
        self.renderer.no_filters = no_filters;
        self.glyph_atlas = None;
        self.opaque = Default::default();
        self.stack += 1;
    }
}

/// The player ([`UiSceneState`]) as the world's resource. A frame's build ([`build_frame`]) runs on the compute pool
/// beside the frame's later systems and is joined in `Last` ([`finish_frame`]); [`UiScene::state`] joins one in flight
/// first, so every system sees the player as the build left it (`Docs/architecture/performance.md` §26).
#[derive(Resource)]
pub struct UiScene(FrameTask<UiSceneState, Built>);

impl UiScene {
    pub fn new(state: UiSceneState) -> Self {
        UiScene(FrameTask::new(state))
    }

    /// The player, a frame's build in flight joined first. `None` only after a panic in that build (the panic went on
    /// in the system that joined it).
    pub fn state(&mut self) -> Option<&mut UiSceneState> {
        self.0.settle()
    }
}

/// A frame's build: its frame (none while the window is hidden) and the overlay's CPU time (when it drew).
struct Built {
    frame: Option<UiFrame>,
    overlay_cpu: Option<std::time::Duration>,
}

/// What the overlay draws this frame ([`UiOverlay`]'s draws, font and images), handed to the build.
struct OverlayInput {
    draws: Vec<ssx_gfx::render::overlay::OverlayDraw>,
    font: String,
    images: Vec<Arc<ImageData>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiBlend {
    Normal,
    Add,
    Multiply,
    Subtract,
    Lighten,
    Darken,
}

impl UiBlend {
    pub const ALL: [UiBlend; 6] =
        [UiBlend::Normal, UiBlend::Add, UiBlend::Multiply, UiBlend::Subtract, UiBlend::Lighten, UiBlend::Darken];

    /// The HAL's blend table (`applyBlendMode` 0x827322B0, table 0x83813AC8; `ui.md` §5.5); `None` draws nothing.
    fn from_mode(b: BlendMode) -> Option<UiBlend> {
        Some(match b {
            BlendMode::Add => UiBlend::Add,
            BlendMode::Multiply => UiBlend::Multiply,
            BlendMode::Subtract => UiBlend::Subtract,
            BlendMode::Lighten => UiBlend::Lighten,
            BlendMode::Darken => UiBlend::Darken,
            BlendMode::Alpha | BlendMode::Erase => return None,
            _ => UiBlend::Normal,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiTexture {
    None,
    Image {
        image: ImageId,
        smooth: bool,
    },
    Gradients,
    /// The glyph cache's texture ([`UiFrame::glyphs`], 8-bit coverage, sampled linearly).
    Glyphs,
    /// A model view's image ([`UiViewImages`]; the world's `model_view`).
    View {
        slot: u32,
        smooth: bool,
    },
}

/// An overlay image index from here on names a model view: `VIEW_IMAGE_BASE + slot` (the world's `model_view`), drawn
/// from the view's image at its logical size (the draw's texels; paint kind 6).
pub const VIEW_IMAGE_BASE: usize = 1 << 20;
/// The most view slots an overlay draw may name.
pub const MAX_VIEW_SLOTS: u32 = 64;

/// Each view slot's image while it shows (`None`: it draws nothing), set by the world's `model_view`.
#[derive(Resource, Clone, Default, ExtractResource)]
#[extract_app(RenderApp)]
pub struct UiViewImages(pub Vec<Option<AssetId<Image>>>);

#[derive(Clone, Copy, Debug)]
pub enum UiOp {
    Draw { draw: u32, first_index: u32, index_count: u32, base_vertex: i32, texture: UiTexture, blend: UiBlend },
    MaskBegin,
    MaskEnd,
    MaskPopBegin,
    MaskPopEnd,
}

/// One frame of the UI, ready for upload.
#[derive(Resource, Clone, Default, ExtractResource)]
#[extract_app(RenderApp)]
pub struct UiFrame {
    pub viewport: UVec2,
    /// Every draw's own copy of its mesh's vertices with absolute indices; consecutive draws of one pipeline and
    /// texture are drawn as one (`gpu::replay`).
    pub vertices: Arc<Vec<[f32; 2]>>,
    /// Per vertex: where the paint is evaluated (equal to the vertex except for 9-slice meshes).
    pub paint_coords: Arc<Vec<[f32; 2]>>,
    /// Per vertex: its draw's record in `draws`.
    pub draw_ids: Arc<Vec<u32>>,
    pub indices: Arc<Vec<u32>>,
    pub draws: Arc<Vec<[f32; DRAW_FLOATS]>>,
    pub ops: Arc<Vec<UiOp>>,
    /// `GRADIENT_ROWS` × 256 straight RGBA8 texels (only the used rows filled).
    pub gradients: Arc<Vec<[u8; 4]>>,
    pub gradient_rows_used: u32,
    pub images: Arc<Vec<Arc<ImageData>>>,
    pub glyphs: Option<Arc<GlyphAtlas>>,
    pub clear: Option<[f32; 3]>,
    /// The model views the frame draws, each with the largest size it is drawn at (pixels of the viewport).
    pub views: Arc<Vec<(u32, UVec2)>>,
    /// The UI's stack the frame is of ([`UiSceneState::new_stack`]): the GPU uploads a new stack's images anew (its
    /// library numbers them from 0 again, and an image's allocation may be at a freed one's address).
    pub stack: u64,
}

impl UiFrame {
    pub fn triangle_count(&self) -> usize {
        let count = |ops: &[UiOp]| -> usize {
            ops.iter()
                .map(|o| match o {
                    UiOp::Draw { index_count, .. } => *index_count as usize / 3,
                    _ => 0,
                })
                .sum()
        };
        count(&self.ops)
    }
}

/// What is drawn over the UI scene's movies (the client mods' scripts', `script::draw`): in the overlay's stage
/// (`ssx_gfx::render::overlay`), its images numbered from 0, its texts in the font library's `font`.
#[derive(Resource, Default)]
pub struct UiOverlay {
    pub draws: Vec<ssx_gfx::render::overlay::OverlayDraw>,
    pub images: Vec<Arc<ImageData>>,
    pub font: String,
    /// The CPU time its commands took in the last frame (the scripts' monitor).
    pub cpu: std::time::Duration,
}

/// Turns a render list into [`UiFrame`] arrays.
struct FrameBuilder<'a> {
    lib: &'a Library,
    /// Images after the library's (the overlay's), numbered from the library's count.
    extra: &'a [Arc<ImageData>],
    vertices: Vec<[f32; 2]>,
    paint_coords: Vec<[f32; 2]>,
    draw_ids: Vec<u32>,
    indices: Vec<u32>,
    draws: Vec<[f32; DRAW_FLOATS]>,
    gradients: Vec<[u8; 4]>,
    gradient_rows: HashMap<*const GradientPaint, u32>,
    glyph_size: (u32, u32),
    views: Vec<(u32, UVec2)>,
}

impl FrameBuilder<'_> {
    /// A per-draw copy of the mesh's vertices with absolute indices; returns (first index, count).
    fn mesh(&mut self, vertices: &[[f32; 2]], paint: &[[f32; 2]], indices: &[u32], draw: u32) -> (u32, u32) {
        let base = self.vertices.len() as u32;
        let r = (self.indices.len() as u32, indices.len() as u32);
        self.vertices.extend_from_slice(vertices);
        self.paint_coords.extend_from_slice(if paint.is_empty() { vertices } else { paint });
        self.draw_ids.resize(self.vertices.len(), draw);
        self.indices.extend(indices.iter().map(|i| i + base));
        r
    }

    fn gradient_row(&mut self, g: &Arc<GradientPaint>) -> u32 {
        let key = Arc::as_ptr(g);
        if let Some(&r) = self.gradient_rows.get(&key) {
            return r;
        }
        let row = (self.gradient_rows.len()).min(GRADIENT_ROWS - 1) as u32;
        let ramp = g.ramp();
        let at = row as usize * 256;
        self.gradients[at..at + 256].copy_from_slice(&ramp);
        self.gradient_rows.insert(key, row);
        row
    }

    /// A draw record for a target of `target` pixels (the viewport).
    fn draw(&mut self, d: &DrawItem, target: Vec2) -> (u32, UiTexture) {
        let xf = d.transform;
        let (inv, kind, rect, tex, texture) = match &d.paint {
            Paint::Solid(c) => (Mat2d::IDENTITY, 0.0, *c, [1.0, 1.0], UiTexture::None),
            Paint::Gradient(g) => {
                let row = self.gradient_row(g);
                let (kind, focal) = match g.kind {
                    GradientKind::Linear => (1.0, 0.0),
                    GradientKind::Radial => (2.0, 0.0),
                    GradientKind::Focal(f) => (3.0, f),
                };
                let v = (row as f32 + 0.5) / GRADIENT_ROWS as f32;
                let inv = g.matrix.inverse().unwrap_or(Mat2d::scale(0.0, 0.0));
                (inv, kind, [v, focal, f32::from(g.spread), 0.0], [256.0, GRADIENT_ROWS as f32], UiTexture::Gradients)
            }
            Paint::Bitmap { bitmap, matrix, smooth, .. }
                if let Some(slot) = bitmap.image.checked_sub(self.lib.images().len() + VIEW_IMAGE_BASE) =>
            {
                match u32::try_from(slot).ok().filter(|&s| s < MAX_VIEW_SLOTS) {
                    Some(slot) => {
                        self.view_drawn(slot, d);
                        let r = bitmap.rect.map(|v| v as f32);
                        let inv = matrix.inverse().unwrap_or(Mat2d::scale(0.0, 0.0));
                        let tex = [(r[2] - r[0]).max(1.0), (r[3] - r[1]).max(1.0)];
                        (inv, 6.0, r, tex, UiTexture::View { slot, smooth: *smooth })
                    }
                    None => (Mat2d::IDENTITY, 0.0, [0.0; 4], [1.0, 1.0], UiTexture::None),
                }
            }
            Paint::Bitmap { bitmap, matrix, repeat, smooth } => {
                let n = self.lib.images().len();
                let img = match bitmap.image.checked_sub(n) {
                    Some(k) => self.extra.get(k),
                    None => Some(self.lib.image(bitmap.image)),
                };
                match img {
                    Some(img) => {
                        let r = bitmap.rect.map(|v| v as f32);
                        let inv = matrix.inverse().unwrap_or(Mat2d::scale(0.0, 0.0));
                        let kind = if *repeat { 5.0 } else { 4.0 };
                        let tex = [img.width as f32, img.height as f32];
                        (inv, kind, r, tex, UiTexture::Image { image: bitmap.image, smooth: *smooth })
                    }
                    // an overlay image no longer in the frame's list: nothing of it is drawn (a clear solid)
                    None => (Mat2d::IDENTITY, 0.0, [0.0; 4], [1.0, 1.0], UiTexture::None),
                }
            }
            // paint kind 7: the glyph coverage scales the colour's alpha (ui_fill.wgsl)
            Paint::Glyph { raster, rect, .. } => {
                let inv = Mat2d::translate(-(raster.x0 as f32), -(raster.y0 as f32));
                let (w, h) = self.glyph_size;
                (inv, 7.0, rect.map(|v| v as f32), [w as f32, h as f32], UiTexture::Glyphs)
            }
        };
        let colour = match &d.paint {
            Paint::Glyph { color, .. } => *color,
            _ => [1.0; 4],
        };
        let lerp_white = matches!(UiBlend::from_mode(d.blend), Some(UiBlend::Multiply | UiBlend::Darken));
        let multiply = if lerp_white { 1.0 } else { 0.0 };
        let c = &d.cxform;
        let rec: [f32; DRAW_FLOATS] = [
            xf.a,
            xf.b,
            xf.c,
            xf.d,
            xf.tx,
            xf.ty,
            target.x,
            target.y, //
            c.mult[0] * colour[0],
            c.mult[1] * colour[1],
            c.mult[2] * colour[2],
            c.mult[3] * colour[3], //
            c.add[0],
            c.add[1],
            c.add[2],
            c.add[3], //
            inv.a,
            inv.b,
            inv.c,
            inv.d,
            inv.tx,
            inv.ty,
            kind,
            multiply, //
            rect[0],
            rect[1],
            rect[2],
            rect[3],
            tex[0],
            tex[1],
            0.0,
            0.0,
        ];
        self.draws.push(rec);
        (self.draws.len() as u32 - 1, texture)
    }

    /// Records the pixel size a view is drawn at: the box of its mesh's vertices under the item's transform.
    fn view_drawn(&mut self, slot: u32, d: &DrawItem) {
        let xf = d.transform;
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for &[x, y] in &d.mesh.vertices {
            let p = Vec2::from(xf.apply(x, y));
            (lo, hi) = (lo.min(p), hi.max(p));
        }
        let size = (hi - lo).max(Vec2::ZERO);
        if !size.is_finite() {
            return;
        }
        let size = UVec2::new(size.x.ceil().min(65_536.0) as u32, size.y.ceil().min(65_536.0) as u32);
        match self.views.iter_mut().find(|(s, _)| *s == slot) {
            Some((_, at)) => *at = at.max(size),
            None => self.views.push((slot, size)),
        }
    }

    /// The draw op of an item; `None` for the modes that draw nothing (alpha, erase).
    fn op(&mut self, d: &DrawItem, target: Vec2) -> Option<UiOp> {
        let blend = UiBlend::from_mode(d.blend)?;
        let (draw, texture) = self.draw(d, target);
        let (first_index, index_count) = self.mesh(&d.mesh.vertices, &d.mesh.paint, &d.mesh.indices, draw);
        Some(UiOp::Draw { draw, first_index, index_count, base_vertex: 0, texture, blend })
    }
}

/// The frame of `list`: its images the library's, then `extra` (the overlay's).
pub fn flatten(lib: &Library, list: &RenderList, glyphs: Option<Arc<GlyphAtlas>>, extra: &[Arc<ImageData>]) -> UiFrame {
    let mut b = FrameBuilder {
        lib,
        extra,
        vertices: Vec::new(),
        paint_coords: Vec::new(),
        draw_ids: Vec::new(),
        indices: Vec::new(),
        draws: Vec::new(),
        gradients: vec![[0; 4]; GRADIENT_ROWS * 256],
        gradient_rows: HashMap::new(),
        glyph_size: glyphs.as_ref().map_or((1, 1), |a| (a.width, a.height)),
        views: Vec::new(),
    };
    let vp = Vec2::new(list.viewport.0 as f32, list.viewport.1 as f32);
    let mut ops = Vec::new();
    for cmd in &list.commands {
        match cmd {
            Command::Draw(d) => ops.extend(b.op(d, vp)),
            Command::MaskBegin => ops.push(UiOp::MaskBegin),
            Command::MaskEnd => ops.push(UiOp::MaskEnd),
            Command::MaskPopBegin => ops.push(UiOp::MaskPopBegin),
            Command::MaskPopEnd => ops.push(UiOp::MaskPopEnd),
        }
    }
    UiFrame {
        viewport: UVec2::new(list.viewport.0, list.viewport.1),
        gradient_rows_used: b.gradient_rows.len() as u32,
        vertices: Arc::new(b.vertices),
        paint_coords: Arc::new(b.paint_coords),
        draw_ids: Arc::new(b.draw_ids),
        indices: Arc::new(b.indices),
        draws: Arc::new(b.draws),
        ops: Arc::new(ops),
        gradients: Arc::new(b.gradients),
        images: Arc::new(lib.images().iter().chain(extra).cloned().collect()),
        glyphs,
        clear: None,
        views: Arc::new(b.views),
        stack: 0,
    }
}

/// The game's UI (one per app): the front end and a level's HUD and pause menu.
#[derive(Resource, Deref, DerefMut)]
pub struct GameUiRes(pub ssx_ui::game::GameUi);

/// The entry modules the UI adds to `Assets<Shader>` from their text (the fill: it draws from its first frame; the
/// globe's): a hook's variant of them is composed from that text (the shell hands this to the renderer's
/// `hooks::HooksPlugin`).
pub fn included_entry(entry: &str) -> Option<&'static str> {
    match entry {
        gpu::HOOK_ENTRY => Some(gpu::FILL_SOURCE),
        globe::render::HOOK_ENTRY => Some(globe::render::GLOBE_SOURCE),
        _ => None,
    }
}

/// Runs the UI: the player in the main world, [`gpu`] in the render world.
pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ExtractResourcePlugin::<UiFrame>::default(),
            ExtractResourcePlugin::<UiViewImages>::default(),
            ExtractComponentPlugin::<UiCamera>::default(),
            ExtractResourcePlugin::<UiHookDrawn>::default(),
            ExtractResourcePlugin::<UiEdges>::default(),
        ))
        .init_resource::<UiFrame>()
        .init_resource::<UiViewImages>()
        .init_resource::<UiHookDrawn>()
        .add_systems(Update, follow_ui_hook)
        .add_systems(PostUpdate, build_frame)
        .add_systems(Last, finish_frame);
        gpu::build(app);
        fade::build(app);
        intro::build(app);
    }
}

/// The content whose client mods may name the UI family's shader hook (`[shaders] ui`, `content.md` §15.6): the game
/// inserts it once its packages are mounted; the hook is requested again when the content's generation moves (a
/// `--mod-dev` package swapped).
#[derive(Resource)]
pub struct UiHookSource {
    pub content: Arc<ssx_assets::content::GameContent>,
    seen: Option<u64>,
}

impl UiHookSource {
    pub fn new(content: Arc<ssx_assets::content::GameContent>) -> Self {
        UiHookSource { content, seen: None }
    }
}

/// The UI hook the fills draw through once composed: its hash and the name it is kept under.
#[derive(Resource, Clone, Default, ExtractResource)]
#[extract_app(RenderApp)]
pub struct UiHookDrawn(pub Option<(u64, String)>);

/// Requests the strongest client mod's UI hook at the first frame and after each content change; a hook not used is
/// reported and the UI's own fill draws.
fn follow_ui_hook(source: Option<ResMut<UiHookSource>>, mut drawn: ResMut<UiHookDrawn>) {
    use ssx_bevy_render::hooks::runtime::{self, HookRequest};
    let Some(mut source) = source else { return };
    let generation = source.content.generation();
    if source.seen == Some(generation) {
        return;
    }
    source.seen = Some(generation);
    let Some(h) = source.content.ui_hook() else {
        drawn.0 = None;
        return;
    };
    let text = match h.text {
        Ok(text) => text,
        Err(why) => {
            warn!("ui: {}'s shader hook {} is not used ({why}); the UI's own fill draws", h.package, h.file);
            drawn.0 = None;
            return;
        }
    };
    let sets = vec![(gpu::HOOK_ENTRY, Vec::new())];
    let hash = runtime::request(HookRequest::own(ssx_content::shader::HookFamily::Ui, &h.file, text, sets));
    match runtime::refusal(hash) {
        None => info!("ui: the fills draw through the shader hook {} ({})", h.file, h.package),
        // the last good hook stays drawn (an edit's refusal under `--mod-dev`), else the UI's own fill
        Some(why) => warn!("ui: {}'s shader hook {} is not used (refused: {why})", h.package, h.file),
    }
    drawn.0 = Some((hash, "ui".to_string()));
}

/// The font of the HUD layout screen's labels: the port's own views' text font (the client scripts' too), in every
/// region's font library.
const HUD_LAYOUT_FONT: &str = "DIN Mittelschrift Std";

/// Starts this frame's build ([`build`]) for the UI camera's viewport.
pub fn build_frame(
    time: Res<Time>,
    scene: Option<ResMut<UiScene>>,
    cameras: Query<&Camera, With<UiCamera>>,
    overlay: Option<Res<UiOverlay>>,
    game: Option<Res<GameUiRes>>,
) {
    let Some(mut scene) = scene else { return };
    let Some(size) = cameras.iter().find_map(|c| c.physical_viewport_size()) else { return };
    let mut overlay = overlay.as_deref().filter(|o| !o.draws.is_empty()).map(|o| OverlayInput {
        draws: o.draws.clone(),
        font: o.font.clone(),
        images: o.images.clone(),
    });
    // (hudlayout1, from PR #166) the HUD layout screen's grid and boxes, after the scripts' draws and outside any clip
    // they left open
    let editor = game.as_deref().map(|g| g.hud_editor_draws()).unwrap_or_default();
    if !editor.is_empty() {
        use ssx_gfx::render::overlay::OverlayDraw;
        let o = overlay.get_or_insert_with(|| OverlayInput {
            draws: Vec::new(),
            font: HUD_LAYOUT_FONT.to_string(),
            images: Vec::new(),
        });
        let open = o.draws.iter().fold(0usize, |n, d| match d {
            OverlayDraw::Clip { .. } => n + 1,
            OverlayDraw::Unclip => n.saturating_sub(1),
            _ => n,
        });
        o.draws.extend(std::iter::repeat_n(OverlayDraw::Unclip, open));
        o.draws.extend(editor);
    }
    let dt = time.delta_secs_f64();
    // PORT(choice): the build (the timelines' advance when playing, the render list, its flattening) runs as a task
    // of Bevy's compute pool beside the frame's later systems, and `finish_frame` joins it in `Last`, before the
    // frame's extract: the same work in the same order on the same player, so the same frame. Run in the system it
    // held PostUpdate's first command sync and every system after it (the racers, the transforms, the visibility) for
    // its 1.5–2 ms on every frame. Bevy's schedule and its command syncs are the port's engine; the console had
    // neither.
    scene.0.spawn(move |s| build(s, size, dt, overlay));
}

/// Advances the timelines (when playing) and flattens this frame's render list for a viewport of `size` pixels.
fn build(s: &mut UiSceneState, size: UVec2, dt: f64, overlay: Option<OverlayInput>) -> Built {
    let _lag = ssx_core::lag::part(|| "ui build");
    let t0 = std::time::Instant::now();
    // (the Enhanced Menus mod's menu changes: only with it (`rider_showcase::enabled`), else the menus as upstream)
    let showcase = ssx_core::rider_showcase::enabled();
    // (the suit window's View More button: its clips back where the menus have them while the menus run)
    if showcase {
        ssx_gfx::render::view_more_restore(&mut s.player);
    }
    if s.playing {
        match s.vm.as_mut() {
            Some(vm) => {
                let _lag = ssx_core::lag::part(|| "vm advance");
                let _ = vm.advance(&mut s.lib, &mut s.player, dt);
            }
            None => drop(s.player.tick(&s.lib, dt)),
        }
    }
    // (the shop button's icon: its picture in the library)
    if showcase {
        ssx_gfx::render::ensure_shop_icon(&mut s.lib);
    }
    // (the equipment's icons rendered from their 3-D models, in the originals' places)
    if ssx_core::icon_studio::enabled() {
        let _lag = ssx_core::lag::part(|| "rendered icons");
        s.lib.apply_rendered_icons();
    }
    // (the test peak: Y "Switch Event" beside Freeride on its drop screen)
    if let Some(vm) = s.vm.as_mut() {
        let show = ssx_assets::content::data::dev_peak::drop_screen();
        let mut cx = vm.ctx(&mut s.lib, &mut s.player);
        ssx_gfx::render::test_peak_callout(&mut cx, show);
        if showcase {
            // (the suit window's gear list five wide: View More in a column of its own)
            ssx_gfx::render::wide_gear_grid(&mut cx);
            // (the options' highlight let go while the shop button has it)
            ssx_gfx::render::shop_menu_sync(&mut cx);
        }
    }
    // (the 3D Rider Select mod: the rider list laid out in a row across the window, each card known by the rider the
    // list's menu has put in it)
    if showcase && let Some(vm) = s.vm.as_mut() {
        let mut cx = vm.ctx(&mut s.lib, &mut s.player);
        ssx_gfx::render::read_rider_menu(&mut cx);
        // (logged as it changes)
        static SEEN: std::sync::Mutex<(usize, usize)> = std::sync::Mutex::new((0, 0));
        let counts = ssx_gfx::render::rider_menu_counts();
        if let Ok(mut seen) = SEEN.lock()
            && *seen != counts
        {
            *seen = counts;
            info!("rider list: the menu has {} cards for {} riders", counts.0, counts.1);
        }
    }
    if showcase {
        ssx_gfx::render::relayout_rider_list(&s.lib, &mut s.player, (size.x, size.y), s.scale_mode);
        ssx_gfx::render::relayout_view_more(&s.lib, &mut s.player);
        ssx_gfx::render::relayout_stat_numbers(&mut s.lib, &mut s.player);
        if let Some(note) = ssx_gfx::render::take_view_more_note() {
            info!("{note}");
        }
        if let Some(note) = ssx_gfx::render::take_gear_debug_note() {
            info!("{note}");
        }
        if let Some(note) = ssx_gfx::render::take_gear_options_note() {
            info!("{note}");
        }
        if let Some(note) = ssx_gfx::render::take_event_tab_note() {
            info!("{note}");
        }
    }
    if s.window_hidden {
        s.last_cpu = t0.elapsed();
        return Built { frame: None, overlay_cpu: None };
    }
    let lag_list = ssx_core::lag::part(|| "list");
    let mut list = if s.hidden {
        RenderList { viewport: (size.x, size.y), ..Default::default() }
    } else {
        let list = s.renderer.build(&s.lib, &s.player, (size.x, size.y), s.scale_mode);
        for note in s.renderer.take_refused() {
            warn!("ui: a shape not drawn: {note}");
        }
        list
    };
    // Docs/research/ui.md §33
    // PORT(choice): beside a stage that a screen covers opaquely (the title's backdrop) a wider window shows black, not
    // the 3-D layer under the screen (the globe), which the game's 16:9 picture never showed under such a screen; black
    // is what the title's backdrop ends in at both edges (at 1920 x 1080: (0, 0, 0) to (0, 1, 2)); the game drew
    // nothing beside its 16:9 stage.
    // PORT(choice): a colour or gradient backdrop over the whole stage (the pause's and the results' dimmers) reaches
    // the window's edges, so the side is dimmed as the stage is; the game drew nothing beside its stage.
    let beside = list.shows_beside_stage();
    let hidden_beside = beside && list.covers_stage(&s.lib, &mut s.opaque);
    if beside {
        list.extend_backdrops();
    }
    // the overlay after the movies (not while the movie manager holds a movie)
    let mut overlay_cpu = None;
    let extra = match overlay {
        Some(o) if !s.hidden => {
            let t = std::time::Instant::now();
            let viewport = (size.x, size.y);
            let stage = ssx_gfx::render::overlay::stage_transform(viewport, s.scale_mode);
            let base = s.lib.images().len();
            let more = s.renderer.overlay(&s.lib, &o.font, &o.draws, stage, viewport, base);
            list.commands.extend(more);
            overlay_cpu = Some(t.elapsed());
            o.images
        }
        _ => Vec::new(),
    };
    let atlas = &s.renderer.glyphs.atlas;
    if s.glyph_atlas.as_ref().is_none_or(|a| a.generation != atlas.generation) {
        s.glyph_atlas = Some(Arc::new(atlas.clone()));
    }
    drop(lag_list);
    let _lag = ssx_core::lag::part(|| "flatten");
    let mut frame = flatten(&s.lib, &list, s.glyph_atlas.clone(), &extra);
    frame.clear = s.clear.or(hidden_beside.then_some([0.0; 3]));
    frame.stack = s.stack;
    s.last_cpu = t0.elapsed();
    Built { frame: Some(frame), overlay_cpu }
}

/// The frame's build joined before the frame's extract: its frame into [`UiFrame`], the overlay's time into
/// [`UiOverlay`].
// PORT(choice): it runs on the main thread (`NonSendMarker`), as the particles' and the snow tracks' joins in `Last`
// do: a join that waits there, while a pool thread runs the build, takes no thread of Bevy's compute pool from the
// frame's other systems; the console had no task pool.
fn finish_frame(
    _main_thread: NonSendMarker,
    scene: Option<ResMut<UiScene>>,
    mut frame: ResMut<UiFrame>,
    overlay: Option<ResMut<UiOverlay>>,
) {
    let Some(mut scene) = scene else { return };
    if !scene.0.pending() {
        return;
    }
    let _lag = ssx_core::lag::part(|| "wait ui build");
    scene.0.settle();
    let Some(built) = scene.0.take_done() else { return };
    if let (Some(mut o), Some(cpu)) = (overlay, built.overlay_cpu) {
        o.cpu = cpu;
    }
    if let Some(f) = built.frame {
        *frame = f;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_gfx::geom::Cxform;
    use ssx_gfx::tess::Mesh;

    /// A library without files: the frames below draw solid fills only.
    struct NoFiles;

    impl ssx_gfx::fs::FileSource for NoFiles {
        fn read(&self, _: &str) -> Option<Vec<u8>> {
            None
        }

        fn exists(&self, _: &str) -> bool {
            false
        }

        fn list(&self, _: &str, _: &str) -> Vec<String> {
            Vec::new()
        }

        fn image(&self, path: &str) -> anyhow::Result<ssx_gfx::image::ImageData> {
            anyhow::bail!("{path}: no files")
        }
    }

    fn draw(mesh: &Arc<Mesh>, blend: BlendMode) -> Command {
        Command::Draw(DrawItem {
            mesh: mesh.clone(),
            paint: Paint::Solid([1.0, 0.0, 0.0, 1.0]),
            transform: Mat2d::IDENTITY,
            cxform: Cxform::default(),
            blend,
        })
    }

    #[test]
    fn every_draw_has_its_own_vertices_its_record_and_absolute_indices() {
        let lib = Library::new(Box::new(NoFiles));
        let quad = Arc::new(Mesh {
            vertices: vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
            indices: vec![0, 1, 2, 0, 2, 3],
            paint: Vec::new(),
        });
        // the same mesh twice, a mask around a third draw, a draw with another blend mode
        let list = RenderList {
            commands: vec![
                draw(&quad, BlendMode::Normal),
                draw(&quad, BlendMode::Normal),
                Command::MaskBegin,
                draw(&quad, BlendMode::Normal),
                Command::MaskEnd,
                draw(&quad, BlendMode::Add),
            ],
            viewport: (64, 64),
            background: None,
            stage: None,
        };
        let f = flatten(&lib, &list, None, &[]);
        assert_eq!(f.vertices.len(), 16);
        assert_eq!(f.paint_coords.len(), 16);
        assert_eq!(*f.draw_ids, [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3]);
        let expected: Vec<u32> = (0..4u32).flat_map(|k| [0, 1, 2, 0, 2, 3].map(|i| i + 4 * k)).collect();
        assert_eq!(*f.indices, expected);
        let draws: Vec<(u32, u32, u32, i32)> = f
            .ops
            .iter()
            .filter_map(|o| match *o {
                UiOp::Draw { draw, first_index, index_count, base_vertex, .. } => {
                    Some((draw, first_index, index_count, base_vertex))
                }
                _ => None,
            })
            .collect();
        // contiguous index ranges in the draws' order (`gpu::replay` joins them into one call per pipeline and texture)
        assert_eq!(draws, [(0, 0, 6, 0), (1, 6, 6, 0), (2, 12, 6, 0), (3, 18, 6, 0)]);
        assert!(matches!(f.ops[2], UiOp::MaskBegin) && matches!(f.ops[4], UiOp::MaskEnd));
    }
}
