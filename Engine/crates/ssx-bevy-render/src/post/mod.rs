//! The game's HDR post chain after Bevy's main pass on the HDR target: × globalLightingMult, the quarter-res
//! luminance and adaptation, the Hable curve, bloom, the colour cube, FXAA and the survival overlays
//! (`Docs/research/post-fog-sky.md` §1, §3, §4, §8, §11; the steps: §"Moved from the code"). The player's
//! anti-aliasing ([`PostLevels::anti_aliasing`]) draws SMAA in the FXAA's place, or neither (`smaa`);
//! Post-Processing off (`SSX_GAME_POST=off`, [`PostLevels::post`]) draws the chain without its bloom and
//! anti-aliasing; the asset viewer alone may draw it without its colour cubes ([`ColourCubes::ViewerIdentity`],
//! `SSX_POST_LUT=identity`).

pub mod adapt;
pub mod cube;
pub mod fsr;
pub mod layers;
pub mod overlay;
mod render;
mod smaa;
pub mod topogrid;

// the world's particles draw in the post chain's pass (`ssx_bevy_world::particles`)
pub use render::{ParticleDraw, set_particle_draw};

use std::f32::consts::PI;

use anyhow::{Context, Result};
use bevy::asset::RenderAssetUsages;
use bevy::prelude::{
    Added, App, Assets, Component, Handle, Image, IntoScheduleConfigs, Mesh3d, Msaa, Plugin, Query, Res, ResMut,
    Resource, Time, UVec4, Update, Vec4, With, World, info, resource_exists,
};
use bevy::render::RenderApp;
use bevy::render::extract_component::ExtractComponent;
use bevy::render::extract_resource::ExtractResource;
use bevy::render::render_resource::{Extent3d, ShaderType, TextureDimension, TextureFormat};
use ssx_assets::postfx;
use ssx_config::port_options::AntiAliasing;
use ssx_content::shader::HookFamily;

use crate::hooks::runtime::{self, HookRequest};
use crate::lighting::GameLighting;

pub struct PostPlugin;

/// Marks the camera the chain runs on (it is given `Hdr` and no Bevy tonemapping).
#[derive(Component, Clone, Copy, Debug, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct GamePostCamera;

/// What the post chain and the sky do, for the HUD.
#[derive(Resource, Clone, Debug)]
#[allow(dead_code)] // read by the HUD once wired
pub struct PostStatus(pub String);

/// The post family's hook module: the composite's (its `composite_pass` and `composite_codes_pass`; no defs).
pub const HOOK_ENTRY: &str = "render/post/post_final.wesl";

/// Shader constants of the chain (`post_common.wesl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct PostUniform {
    /// Hable `(A, B, B·C, D·E)` (`HDRUpdater_Update` 0x82FE45E0 constants).
    pub hable_a: Vec4,
    /// `(D·F, E/F, 1/H(W), 0)`.
    pub hable_b: Vec4,
    /// `(globalLightingMult, dynamicExposureKeyValue, dynamicExposureAdaptionRate, dt)`.
    pub exposure: Vec4,
    /// `(bloom_threshold stops, bloom_weight, bloom active 0/1, adaptation: [`adapt::AdaptMode`])`.
    pub bloom: Vec4,
    /// Bloom blur: tap weights `(w0+w1, w2+w3, w4, 0)` and offsets in texels.
    pub blur_h_samples: Vec4,
    pub blur_h_offsets: Vec4,
    pub blur_v_samples: Vec4,
    pub blur_v_offsets: Vec4,
    /// `(full width, full height, quarter width, quarter height)`; filled per view.
    pub sizes: UVec4,
    /// The shader clock (Bevy's wrapped seconds), -, -, -: a package's post hook's `time` (`content.md` §15.6).
    pub clock: Vec4,
}

/// Everything the render world needs, extracted every frame it changes.
#[derive(Resource, Clone, ExtractResource)]
#[extract_app(RenderApp)]
pub struct PostSettings {
    pub uniform: PostUniform,
    /// The shader hook the drop's preset names (a package's preset or patch in its place, `content.md` §15.6): its
    /// hash and the name it is kept under; the composite draws through it once composed.
    pub hook: Option<(u64, String)>,
    /// The preset's 32³ colour cube (Rgba8Unorm, R along x, G along y, B along z).
    pub lut: Handle<Image>,
    /// Meshes are spawned (the adaptation starts then).
    pub scene_ready: bool,
    /// A `--screenshot` capture: the adaptation starts converged and holds the current luminance while the clock
    /// stands (reproducible captures).
    pub converge: bool,
}

/// The player's post levels (`settings.json`'s `bloom`, `anti_aliasing` and `game_post`, the game's `--no-bloom` /
/// `--anti-aliasing` and the launcher's `SSX_GAME_POST=off`): the game's chain, bloom and FXAA, by default
/// (`Docs/architecture/performance.md` §31.4, §59; `game-shell.md` "The Effects switches").
// PORT(choice): the bloom and the FXAA can be switched off for slower machines, each for a measured saving (1920 ×
// 1080 on the development laptop's Arc iGPU: bloom off 0.18 ms less GPU and 0.39 ms a frame, FXAA off 0.24–0.27 ms
// less GPU); off, the bloom is the chain's own no-bloom path (a lighting preset's `bloom.z` = 0: no threshold or blur
// passes, no bloom in the tone map, no particle bloom) and the composite reads the tone-mapped frame without FXAA. The
// Post-Processing switch (`post`) turns the bloom and the FXAA off together and nothing else: it keeps everything the
// player can see in play, drawn as the game draws it — the exposure and the tone map, the colour cube, the survival
// overlays (the thin-air, cold and physical-damage vignettes of `world_entity_controllers_default.lua`'s post-FX
// tracks), the pulse goggles' TOPOGRID, the particles and the LDR translucents (the ghosts, the helicopter's windows,
// the geotags). Until 2026-12-06 it dropped the colour cube too, and a night drop's darkness with it: Snake Bite's
// Survive It with the head lamp out measured a mean scene grey of 13.4 / 18.6 / 28.1 at three spots against the
// game's 2.0 / 4.5 / 10.8 (the original 2.6 / 3.8 / 8.1): what the player could see was not the game's. The cube costs
// next to nothing: 1280 × 720 on the development laptop's Arc iGPU, `--benchmark alps whitehorn` twice each, the post
// pass 1.25 → 1.28 ms on alps and 1.20 → 1.23 ms on whitehorn with the cube kept, within the runs' own spread. The
// console always drew the whole chain (FXAA forced on by FUN_82FD08B0). The anti-aliasing's choices besides the FXAA:
// `AntiAliasing`'s.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq, ExtractResource)]
#[extract_app(RenderApp)]
pub struct PostLevels {
    pub bloom: bool,
    /// The scene's anti-aliasing the player asks for (the game's FXAA, SMAA in its place, or none).
    pub anti_aliasing: AntiAliasing,
    /// The player's Post-Processing; off, the bloom and the anti-aliasing are off whatever `bloom` and
    /// `anti_aliasing` say.
    pub post: bool,
}

impl Default for PostLevels {
    fn default() -> PostLevels {
        PostLevels { bloom: true, anti_aliasing: AntiAliasing::Fxaa, post: true }
    }
}

impl PostLevels {
    /// The levels the player's settings ask for: `--no-bloom`, `--anti-aliasing` and the launcher's
    /// `SSX_GAME_POST=off`.
    pub fn of(bloom: bool, anti_aliasing: AntiAliasing) -> PostLevels {
        PostLevels { bloom, anti_aliasing, post: !env_is("SSX_GAME_POST", "off") }
    }

    /// The bloom is drawn.
    pub fn bloom_drawn(self) -> bool {
        self.bloom && self.post
    }

    /// The anti-aliasing asked for under the Post-Processing switch (off: none). The chain draws it once its passes
    /// are ready, the one it drew before until then (`smaa::AntiAliasingDrawn`).
    pub fn anti_aliasing_asked(self) -> AntiAliasing {
        match self.post {
            true => self.anti_aliasing,
            false => AntiAliasing::Off,
        }
    }
}

/// The shaders of this module, registered as the game embeds them: at its build (below), and through the shell's
/// `hooks::shaders::embed` for the shader hooks' check (`ssx-shader-check`), which composes them without a game.
pub fn embed_shaders(app: &mut App) {
    // PORT(choice): `post_common.wesl`, the WESL module the chain's shaders and the particles' (`particles.wesl`,
    // `particles_pass.wesl`) import, is loaded here at the plugin's build and kept for the app's life
    // (`load_shader_library!`, as Bevy 0.20 loads its own imported modules): Bevy's `ShaderLoader` loads no
    // `package::` import, so a module first asked for by the chain's `init_pipelines` in `RenderStartup` raced the
    // particles' `init_pipelines` there, and an importer that reached the `ShaderCache` first logged "module not
    // found" and was re-queued (it compiled the next frame). The console compiles its effects offline (the `.fxo`
    // files).
    crate::load_shader_library(app, "ssx_bevy/render/post/post_common.wesl", include_bytes!("post_common.wesl"));
    crate::embed_asset(app, "ssx_bevy/render/post/post_downsample.wesl", include_bytes!("post_downsample.wesl"));
    crate::embed_asset(app, "ssx_bevy/render/post/post_adapt.wesl", include_bytes!("post_adapt.wesl"));
    crate::embed_asset(app, "ssx_bevy/render/post/post_bloom.wesl", include_bytes!("post_bloom.wesl"));
    crate::embed_asset(app, "ssx_bevy/render/post/post_final.wesl", include_bytes!("post_final.wesl"));
    crate::embed_asset(app, "ssx_bevy/render/post/post_fxaa.wesl", include_bytes!("post_fxaa.wesl"));
}

impl Plugin for PostPlugin {
    fn build(&self, app: &mut App) {
        embed_shaders(app);
        // the chain runs on the cameras a level's settings give it; without them Bevy's tonemapping draws
        app.init_resource::<PostLevels>().add_systems(Update, (tick.run_if(resource_exists::<PostSettings>), msaa_off));
        // a lighting cross-fade's frame: the curve, the exposure and the bloom's levels
        use crate::lighting::fade::{LightingFadeSet, faded};
        app.add_systems(Update, follow_lighting.after(LightingFadeSet).run_if(faded));
        layers::build(app);
        overlay::build(app);
        topogrid::build(app);
        render::build(app);
        fsr::build(app);
        ssx_bevy_core::level_scope::scoped::<PostSettings>(app);
        ssx_bevy_core::level_scope::scoped::<cube::FrameCube>(app);
        ssx_bevy_core::level_scope::scoped::<overlay::ScreenEffects>(app);
        app.add_systems(ssx_bevy_core::level_scope::LevelStartup, |status: Option<Res<PostStatus>>| {
            if let Some(s) = status {
                info!("{}", s.0);
            }
        });
    }
}

/// A level starts or ends: the screen effects' maps back to the stand-ins.
pub fn reset_level(world: &mut World) {
    overlay::reset(world);
    topogrid::reset(world);
}

/// Whether environment variable `key` is set to `value` (debug switches).
pub fn env_is(key: &str, value: &str) -> bool {
    std::env::var(key).is_ok_and(|v| v.eq_ignore_ascii_case(value))
}

/// Hable / Uncharted-2 curve as the shader evaluates it.
pub fn hable(x: f32, [a, b, c, d, e, f]: [f32; 6]) -> f32 {
    ((x * (a * x + c * b) + d * e) / (x * (a * x + b) + d * f)) - e / f
}

/// `PostFX_GaussianWeights9` (0x8347AD88) and `PostFX_Bloom_SetBlurSamplesOffsets` (0x83479B50): weights and offsets.
fn gaussian_taps(sigma: f32) -> (Vec4, Vec4) {
    let mut w = [0.0f32; 9];
    for (i, v) in w.iter_mut().enumerate() {
        let x = i as f32 - 4.0;
        *v = (-x * x / (2.0 * sigma * sigma)).exp() / (2.0 * PI * sigma * sigma);
    }
    let sum: f32 = w.iter().sum();
    w.iter_mut().for_each(|v| *v /= sum);
    let outer = 3.0 + w[0] / (w[0] + w[1]);
    let inner = 1.0 + w[2] / (w[2] + w[3]);
    (Vec4::new(w[0] + w[1], w[2] + w[3], w[4], 0.0), Vec4::new(-outer, -inner, inner, outer))
}

fn lut_image(cube: &postfx::ColourCube) -> Image {
    let n = postfx::CUBE_SIZE as u32;
    let size = Extent3d { width: n, height: n, depth_or_array_layers: n };
    Image::new(size, TextureDimension::D3, cube.rgba8(), TextureFormat::Rgba8Unorm, RenderAssetUsages::RENDER_WORLD)
}

/// The colour cubes a level's post chain applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourCubes {
    /// The drop's preset's cube and the frames' stacks: the game's levels, always.
    Game,
    /// An identity cube and no stacks: the asset viewer's debug view (`SSX_POST_LUT=identity`, read by the viewer
    /// alone: `render::debug_views::colour_cubes`).
    ViewerIdentity,
}

/// The drop's post-FX constants and colour cube, loaded off the app, and the HUD status.
pub struct PostLoad {
    uniform: PostUniform,
    lut: Image,
    /// The stacks for the frames' cubes (`cube`; none in the viewer's [`ColourCubes::ViewerIdentity`] or when they
    /// failed to load).
    frame_cube: Option<cube::FrameCube>,
    converge: bool,
    hook: Option<(u64, String)>,
    pub status: String,
}

/// Loads the drop's post-FX preset and builds the constants (any thread); `converge`: a `--screenshot` capture;
/// `cubes`: the game's, or the viewer's identity.
pub fn load(lighting: &GameLighting, root: &std::path::Path, converge: bool, cubes: ColourCubes) -> Result<PostLoad> {
    let name = lighting.postfx.clone().context("the drop names no post-FX preset")?;
    let (preset, build) = postfx::load_presets(root, &[name.as_str()])?.pop().context("preset not built")?;
    let l = lighting;
    let ([a, b, c, d, e, f], white) = curve(l);
    let blur = preset.bloom_blur().context("preset has no bloom_blur_x/y")?;
    let (hs, ho) = gaussian_taps(blur[0]);
    let (vs, vo) = gaussian_taps(blur[1]);
    let glm = l.f("globalLightingMult");
    let mut uniform = PostUniform {
        bloom: Vec4::new(0.0, 0.0, f32::from(u8::from(preset.bloom_active())), 1.0),
        blur_h_samples: hs,
        blur_h_offsets: ho,
        blur_v_samples: vs,
        blur_v_offsets: vo,
        ..Default::default()
    };
    lighting_constants(l, &mut uniform);
    let identity = cubes == ColourCubes::ViewerIdentity;
    let cube = if identity { postfx::ColourCube::identity() } else { build.cube.clone() };
    let lut = lut_image(&cube);
    let frame_cube =
        if identity { Ok(None) } else { cube::FrameCube::load(root, &preset.colour_cubes, &build).map(Some) };
    let (frame_cube, frames) = match frame_cube {
        Ok(c) => (c, ""),
        Err(e) => {
            bevy::prelude::warn!("the frames' colour cubes: the stacks did not load ({e:#}); the drop's cube stays");
            (None, " | the frames' colour cubes NOT built")
        }
    };

    // the drop's preset's shader hook (a package's preset or patch in its place): the composite draws through it
    let (hook, hook_status) = match ssx_assets::content::GameContent::of(root).postfx_hook(&name) {
        None => (None, String::new()),
        Some(h) => match h.text {
            Ok(text) => {
                let r = HookRequest::own(HookFamily::Post, &h.file, text, vec![(HOOK_ENTRY, Vec::new())]);
                let hash = runtime::request(r);
                match runtime::refusal(hash) {
                    None => {
                        (Some((hash, format!("postfx:{name}"))), format!(" | shader hook {} ({})", h.file, h.package))
                    }
                    Some(why) => (None, format!(" | shader hook {} NOT used: refused: {why}", h.file)),
                }
            }
            Err(why) => (None, format!(" | shader hook of {} NOT used: {why}", h.package)),
        },
    };
    let groups: Vec<&str> = preset.colour_cubes.iter().map(|c| c.group.as_str()).collect();
    let second = if build.needs_second_lut { " (depth-blended 2nd LUT NOT built)" } else { "" };
    let status = format!(
        "post: game HDR chain, preset {name} | x gLM {glm} | key {} rate {} | Hable A{a} B{b} C{c} D{d} E{e} F{f} W{white}\n\
         bloom {} thr {} stops w {} sigma {:?} | colour cube {}{second} (max delta {}){}\n\
         as the game: L16 luminance chain (BlitL16 mips), FXAA, no MSAA; samplers from hdr/postfx/fxaa.fxo{hook_status}",
        uniform.exposure.y,
        uniform.exposure.z,
        if preset.bloom_active() { "on" } else { "off" },
        uniform.bloom.x,
        uniform.bloom.y,
        blur,
        groups.join("+"),
        build.cube.max_deviation(),
        if identity { " BYPASSED (the viewer's SSX_POST_LUT=identity)" } else { frames },
    );
    Ok(PostLoad { uniform, lut, frame_cube, converge, hook, status })
}

/// The preset's tone curve `A…F` and `W` (`HdrLighting_UpdateFromAttrib` 0x82FE4BF8).
fn curve(l: &GameLighting) -> ([f32; 6], f32) {
    let curve = [
        l.f("toneMappingShoulderStrength"),
        l.f("toneMappingLinearStrength"),
        l.f("toneMappingLinearAngle"),
        l.f("toneMappingToeStrength"),
        l.f("toneMappingToeNumerator"),
        l.f("toneMappingToeDenominator"),
    ];
    (curve, l.f("toneMappingLinearWhite"))
}

/// The constants the lighting preset gives the chain (0x82FE45E0), at the load and on a cross-fade's frames.
fn lighting_constants(l: &GameLighting, u: &mut PostUniform) {
    let (curve, white) = curve(l);
    let [a, b, c, d, e, f] = curve;
    let h_white = hable(white, curve);
    u.hable_a = Vec4::new(a, b, b * c, d * e);
    u.hable_b = Vec4::new(d * f, e / f, 1.0 / h_white, 0.0);
    u.exposure = Vec4::new(
        l.f("globalLightingMult"),
        l.f("dynamicExposureKeyValue"),
        l.f("dynamicExposureAdaptionRate"),
        u.exposure.w,
    );
    (u.bloom.x, u.bloom.y) = (l.f("bloom_threshold"), l.f("bloom_weight"));
}

fn follow_lighting(lighting: Res<GameLighting>, settings: Option<ResMut<PostSettings>>) {
    if let Some(mut settings) = settings {
        lighting_constants(&lighting, &mut settings.uniform);
    }
}

/// Hands the loaded chain to the world: the cube's image and [`PostSettings`].
pub fn insert(world: &mut World, load: PostLoad) -> Result<()> {
    let lut = world.get_resource_mut::<Assets<Image>>().context("no image assets")?.add(load.lut);
    world.insert_resource(PostSettings {
        uniform: load.uniform,
        hook: load.hook,
        lut,
        scene_ready: false,
        converge: load.converge,
    });
    if let Some(c) = load.frame_cube {
        world.insert_resource(c);
    }
    Ok(())
}

fn tick(time: Res<Time>, meshes: Query<(), With<Mesh3d>>, mut settings: ResMut<PostSettings>) {
    settings.uniform.exposure.w = time.delta_secs();
    settings.uniform.clock.x = time.elapsed_secs_wrapped();
    settings.scene_ready = !meshes.is_empty();
}

/// The game draws its scene without MSAA; its anti-aliasing is the FXAA post pass.
fn msaa_off(mut cameras: Query<&mut Msaa, Added<GamePostCamera>>) {
    for mut msaa in &mut cameras {
        *msaa = Msaa::Off;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaussian_taps_sum_to_one_and_mirror() {
        let (s, o) = gaussian_taps(3.0);
        assert!((2.0 * s.x + 2.0 * s.y + s.z - 1.0).abs() < 1e-6);
        assert!(o.x < -3.0 && o.x > -4.0 && o.y < -1.0 && o.y > -2.0 && o.z == -o.y && o.w == -o.x);
    }

    #[test]
    fn hable_is_zero_at_zero() {
        let curve = [0.22, 0.3, 0.1, 0.2, 0.01, 0.3];
        assert!(hable(0.0, curve).abs() < 1e-7);
        assert!(hable(3.0, curve) > hable(1.0, curve));
    }
}
