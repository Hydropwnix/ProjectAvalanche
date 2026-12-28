//! The racers' ribbon trails drawn (`Docs/research/bots.md` §17): per racer its `RibbonRenderObj` (ctor 0x82FC8F90,
//! vtable 0x8219F1D8) — the console's hexagonal tube, here through the port's trail
//! (`ssx_physics::session::bots::ribbon::smooth`), built each frame for the drawn camera (0x82FC8810) — with
//! `ribbon.fxo` `translucent` (`ribbon.wesl`). The trails come from the racers' update (`ride::bots`, [`RibbonDraws`]).
//!
//! Each racer's tube is drawn from its frame in one storage buffer of a frame per pool entity, which the render world
//! overwrites in place with one write each frame ([`RibbonFrames`], [`write_frames`]), through one static mesh: each
//! vertex's number and the 511 segments' indices. After the level's start no mesh, material or bind group changes.

use bevy::asset::{AssetId, RenderAssetUsages};
use bevy::camera::visibility::{NoFrustumCulling, VisibilitySystems};
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexFormat};
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin};
use bevy::prelude::{
    AlphaMode, App, Asset, Assets, Camera, Commands, DetectChangesMut, Entity, GlobalTransform, Handle,
    IntoScheduleConfigs, Mesh, Mesh3d, MeshMaterial3d, Name, PostUpdate, Query, Res, ResMut, Resource, Transform,
    TypePath, Vec4, Visibility, info, warn,
};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    AsBindGroup, BlendComponent, BlendFactor, BlendOperation, BlendState, BufferUsages, CompareFunction, Face,
    RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::render::renderer::RenderQueue;
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use bevy::shader::ShaderRef;
use ssx_formats::fxo::state;
use ssx_physics::session::bots::RACER_POOL;
use ssx_physics::session::bots::ribbon::{self, SIDES, TubeVertex};
// smooth trails (pull request #168)
use ssx_physics::session::bots::ribbon::smooth::{self, TRAIL_POINTS, TRAIL_VERTICES, TrailDraw, TrailTube};

use crate::fx_states;
use crate::hooks::follow::{FollowedHooks, FollowedMaterial, HookSource, follow_content};
use crate::hooks::runtime::{self, HookedMaterial, PipelineEntries};
use crate::objects::material::{LDR_FRAME_FORMAT, LDR_POST_PARTICLES_LABEL};

const SHADER_PATH: &str = "embedded://ssx_bevy/render/ribbon/ribbon.wesl";
/// The effect (`[0x8219F15C]` "ribbon", loaded by 0x82FC8ED0) and its only technique.
const EFFECT: &str = "ribbon";
const TECHNIQUE: &str = "translucent";

/// A frame's head (`ribbon.wesl` `frames`): `ribbonColour` (four floats), the point count (a `u32`) and the pad
/// to the vertices' 16-byte alignment.
const FRAME_HEAD: usize = 32;
/// One vertex as the console's (0x30 bytes, decl 0x82FC82A8): position, radial direction and colour, a float4 each.
const VERTEX_BYTES: usize = 48;
/// A frame's size: the head and a trail's 3072 vertices ([`TRAIL_POINTS`]; the console's two dynamic buffers held 768,
/// 0x82FC82A8); the frames' stride in the buffer (a multiple of 16).
const FRAME_BYTES: usize = FRAME_HEAD + TRAIL_VERTICES * VERTEX_BYTES;

/// The tube mesh's only attribute: each vertex's number in the console's buffer (6 · point + side), by which the
/// vertex shader reads it from the frame buffer. Its id is the render object's vtable, apart from Bevy's own ids.
pub const ATTRIBUTE_RIBBON_VERTEX: MeshVertexAttribute =
    MeshVertexAttribute::new("RibbonVertex", 0x8219_F1D8, VertexFormat::Uint32);

#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct RibbonParams {
    /// `distanceFadeStart`, `distanceFadeEnd`, 0, 0.
    pub fade: Vec4,
    /// The racer's frame in the frames buffer: its pool entity.
    pub racer: u32,
}

/// The effect's pass states (`fxo_dump ribbon.fxo --states`): CULLMODE, ZFUNC / ZWRITEENABLE and the blend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RibbonStates {
    pub cull: Option<Face>,
    pub depth: CompareFunction,
    pub depth_write: bool,
    pub blend: Option<BlendState>,
}

/// A racer's `ribbon` effect instance.
#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
#[bind_group_data(RibbonPipelineKey)]
pub struct RibbonMaterial {
    #[uniform(0)]
    pub params: RibbonParams,
    /// The racers' frames, one per pool entity ([`write_frame`]: `ribbonColour`, the trail's point count, the tube's
    /// vertices).
    #[storage(1, read_only, visibility(vertex))]
    pub frames: Handle<ShaderBuffer>,
    pub states: RibbonStates,
    /// Drawn into the tone-mapped 8-bit frame (the game's post chain runs), else into Bevy's HDR target.
    pub ldr: bool,
    /// A package's hook of the ribbon family drawn (its variant's hash once composed and validated: `render::hooks`;
    /// `content.md` §15.14); `None` the family's own shader.
    pub hook: Option<u64>,
    /// The hook a package's `[shaders] ribbon` names and the key it is kept under, followed while it composes.
    pub hook_wanted: Option<(u64, String)>,
    /// The rounds of def sets the drawn hook has had admitted (`hooks::runtime::epoch`).
    pub hook_epoch: u64,
}

impl HookedMaterial for RibbonMaterial {
    fn hook_wanted(&self) -> Option<&(u64, String)> {
        self.hook_wanted.as_ref()
    }

    fn hook_drawn(&self) -> (Option<u64>, u64) {
        (self.hook, self.hook_epoch)
    }

    fn set_hook_drawn(&mut self, hook: Option<u64>, epoch: u64) {
        self.hook = hook;
        self.hook_epoch = epoch;
    }
}

impl FollowedMaterial for RibbonMaterial {
    fn set_hook_wanted(&mut self, wanted: Option<(u64, String)>) {
        self.hook_wanted = wanted;
    }
}

/// The ribbon family's entry module in a hook variant: the trail's vertex and fragment shader (no prepass).
const HOOK_ENTRIES: PipelineEntries = PipelineEntries {
    fragment: "render/ribbon/ribbon.wesl",
    vertex: Some("render/ribbon/ribbon.wesl"),
    prepass_vertex: None,
    prepass_fragment: "render/ribbon/ribbon.wesl",
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RibbonPipelineKey {
    pub ldr: bool,
    pub states: RibbonStates,
    pub hook: Option<u64>,
    pub hook_epoch: u64,
}

impl From<&RibbonMaterial> for RibbonPipelineKey {
    fn from(m: &RibbonMaterial) -> Self {
        RibbonPipelineKey { ldr: m.ldr, states: m.states, hook: m.hook, hook_epoch: m.hook_epoch }
    }
}

impl Material for RibbonMaterial {
    fn vertex_shader() -> ShaderRef {
        SHADER_PATH.into()
    }

    fn fragment_shader() -> ShaderRef {
        SHADER_PATH.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    /// The `translucent` pass's states ([`RibbonStates`]) and the mesh's one attribute. `RibbonRenderObj` is the bin
    /// `Translucent` (`renderbins.xml`), which main.scrape draws in `TranslucentPass_PostParticles`: into the
    /// tone-mapped 8-bit frame after the particles, as the geotags (`geotags.md` §6).
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[ATTRIBUTE_RIBBON_VERTEX.at_shader_location(0)])?];
        // every vertex has a colour (the frame's; the mesh has none): Bevy's `VertexOutput` carries it under this def
        descriptor.vertex.shader_defs.push("VERTEX_COLORS".into());
        if let Some(fragment) = descriptor.fragment.as_mut() {
            fragment.shader_defs.push("VERTEX_COLORS".into());
        }
        // PORT(choice): a trail drawn through a package's hook carries each point's place along it (0 the oldest
        // point, 1 the racer's) in Bevy's `VertexOutput` UV 0 (`VERTEX_UVS_A`, and `VERTEX_UVS` as Bevy sets it with
        // it), which the hook reads as `SurfaceIn.along`; the mesh has no UV and a trail without a hook keeps the
        // effect's own defs. The console had no package code (the ribbon effect's pixel shader reads only the colour).
        if key.bind_group_data.hook.is_some() {
            for defs in std::iter::once(&mut descriptor.vertex.shader_defs)
                .chain(descriptor.fragment.as_mut().map(|f| &mut f.shader_defs))
            {
                defs.extend(["VERTEX_UVS_A".into(), "VERTEX_UVS".into()]);
            }
        }
        let s = key.bind_group_data.states;
        descriptor.primitive.cull_mode = s.cull;
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_compare = Some(s.depth);
            depth.depth_write_enabled = Some(s.depth_write);
        }
        let Some(fragment) = descriptor.fragment.as_mut() else { return Ok(()) };
        let Some(Some(target)) = fragment.targets.first_mut() else { return Ok(()) };
        target.blend = s.blend;
        if key.bind_group_data.ldr {
            target.format = LDR_FRAME_FORMAT;
            descriptor.label = Some(LDR_POST_PARTICLES_LABEL.into());
        }
        if let Some(hash) = key.bind_group_data.hook {
            runtime::specialize(descriptor, hash, &HOOK_ENTRIES);
        }
        Ok(())
    }
}

/// An Xbox 360 blend factor (`ssx_formats::fxo::state::blend_name`) as wgpu's; the constant blend factors (12, 13)
/// have none here: no blend constant is set.
fn blend_factor(v: u32) -> Option<BlendFactor> {
    Some(match v {
        0 => BlendFactor::Zero,
        1 => BlendFactor::One,
        4 => BlendFactor::Src,
        5 => BlendFactor::OneMinusSrc,
        6 => BlendFactor::SrcAlpha,
        7 => BlendFactor::OneMinusSrcAlpha,
        8 => BlendFactor::Dst,
        9 => BlendFactor::OneMinusDst,
        10 => BlendFactor::DstAlpha,
        11 => BlendFactor::OneMinusDstAlpha,
        16 => BlendFactor::SrcAlphaSaturated,
        _ => return None,
    })
}

/// BLENDOP / BLENDOPALPHA (ADD, SUBTRACT, MIN, MAX, REVSUBTRACT).
fn blend_operation(v: u32) -> Option<BlendOperation> {
    Some(match v {
        0 => BlendOperation::Add,
        1 => BlendOperation::Subtract,
        2 => BlendOperation::Min,
        3 => BlendOperation::Max,
        4 => BlendOperation::ReverseSubtract,
        _ => return None,
    })
}

/// The `translucent` pass's states as the effect file holds them: ZENABLE, ZFUNC GREATEREQUAL, ZWRITEENABLE FALSE,
/// CULLMODE CW, ALPHABLENDENABLE with SRCALPHA / ONE / ADD and the separate alpha blend ONE / ONE / ADD.
fn load_states() -> anyhow::Result<RibbonStates> {
    use anyhow::Context;
    let get = |name: &str| -> anyhow::Result<u32> {
        let (s, _, _) = state::RENDER_STATES.iter().find(|(_, n, _)| *n == name).context("no such render state")?;
        fx_states::render_state(EFFECT, TECHNIQUE, *s)
    };
    let component = |src: &str, dst: &str, op: &str| -> anyhow::Result<BlendComponent> {
        let (s, d, o) = (get(src)?, get(dst)?, get(op)?);
        Ok(BlendComponent {
            src_factor: blend_factor(s).with_context(|| format!("{src} {s}"))?,
            dst_factor: blend_factor(d).with_context(|| format!("{dst} {d}"))?,
            operation: blend_operation(o).with_context(|| format!("{op} {o}"))?,
        })
    };
    let blend = if get("ALPHABLENDENABLE")? == 0 {
        None
    } else {
        let color = component("SRCBLEND", "DESTBLEND", "BLENDOP")?;
        let alpha = if get("SEPARATEALPHABLENDENABLE")? == 0 {
            color
        } else {
            component("SRCBLENDALPHA", "DESTBLENDALPHA", "BLENDOPALPHA")?
        };
        Some(BlendState { color, alpha })
    };
    let (depth, depth_write) = fx_states::depth_test(EFFECT, TECHNIQUE)?;
    Ok(RibbonStates { cull: fx_states::cull(EFFECT, TECHNIQUE)?, depth, depth_write, blend })
}

/// `distanceFadeStart` and `distanceFadeEnd`: the effect's defaults (20, 80). The parameters' scope `RIBBON` is one
/// no code registers (the registry compares the names, 0x82A90978; "RIBBON" and the two names are in no file but the
/// two `ribbon.fxo`), so no value replaces them.
fn load_fade() -> anyhow::Result<Vec4> {
    let start = fx_states::param_default(EFFECT, "distanceFadeStart")?[0];
    let end = fx_states::param_default(EFFECT, "distanceFadeEnd")?[0];
    Ok(Vec4::new(start, end, 0.0, 0.0))
}

/// Each racer's trail for this frame (`None`: no ribbon): its record interpolated by the racers' update
/// (`ride::bots`) between the last two steps' and its points at the record's time.
#[derive(Resource, Default)]
pub struct RibbonDraws {
    pub racers: Vec<Option<TrailDraw>>,
}

/// A racer's render object: its entity, its trail's tube (with the hexagon, render obj +0x60…+0xB0) and the frame's
/// vertices.
struct RibbonObject {
    entity: Entity,
    // smooth trails (pull request #168)
    trail: TrailTube,
    vertices: Vec<TubeVertex>,
}

/// The level's ribbons: per pool entity its render object.
#[derive(Resource)]
pub struct Ribbons {
    racers: Vec<RibbonObject>,
}

/// The racers' frames as the buffer holds them, racer `k`'s at `k ·` [`FRAME_BYTES`], and the end of this frame's
/// drawn ones: the main world's, filled by [`build`] (a frame per pool entity), and the render world's copy up to that
/// end, written by [`write_frames`]. Between the drawn frames lie a hidden racer's last bytes, which no draw reads.
#[derive(Resource, Default)]
pub struct RibbonFrames {
    buffer: AssetId<ShaderBuffer>,
    bytes: Vec<u8>,
    end: usize,
}

impl RibbonFrames {
    /// Racer `k`'s frame (`k` below the pool), the end moved past it.
    fn write(&mut self, k: usize, colour: Vec4, points: usize, vertices: &[TubeVertex]) {
        let at = k * FRAME_BYTES;
        if let Some(out) = self.bytes.get_mut(at..at + FRAME_BYTES) {
            self.end = self.end.max(at + write_frame(out, colour, points, vertices));
        }
    }
}

fn put_floats(out: &mut [u8; 16], v: [f32; 4]) {
    for (bytes, x) in out.as_chunks_mut::<4>().0.iter_mut().zip(v) {
        *bytes = x.to_le_bytes();
    }
}

/// A ribbon's frame into `out` (one frame's bytes) as the buffer holds it (`ribbon.wesl` `frames`, little-endian):
/// `ribbonColour`, the trail's point count, the pad, then per vertex its position (w 1), its radial direction (w 0)
/// and its colour — at most the points `out` holds ([`TRAIL_POINTS`] of six vertices in a [`FRAME_BYTES`] frame).
/// Returns the bytes written.
fn write_frame(out: &mut [u8], colour: Vec4, points: usize, vertices: &[TubeVertex]) -> usize {
    let holds = out.len().saturating_sub(FRAME_HEAD) / (SIDES * VERTEX_BYTES);
    let points = points.min(holds).min(vertices.len() / SIDES);
    let (head, body) = out.split_at_mut(FRAME_HEAD);
    let (floats, _) = head.as_chunks_mut::<16>();
    put_floats(&mut floats[0], colour.to_array());
    floats[1] = [0; 16];
    floats[1][..4].copy_from_slice(&(points as u32).to_le_bytes());
    for (v, out) in vertices.iter().take(SIDES * points).zip(body.as_chunks_mut::<VERTEX_BYTES>().0) {
        let (lanes, _) = out.as_chunks_mut::<16>();
        put_floats(&mut lanes[0], v.position.extend(1.0).to_array());
        put_floats(&mut lanes[1], v.direction.extend(0.0).to_array());
        put_floats(&mut lanes[2], v.colour.to_array());
    }
    FRAME_HEAD + SIDES * points * VERTEX_BYTES
}

/// The tube every ribbon draws: each vertex's number (0…3071) and the segments of [`TRAIL_POINTS`] points in the
/// console's index layout (`smooth::trail_indices`, 18 396 indices).
fn tube_mesh() -> Mesh {
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(ATTRIBUTE_RIBBON_VERTEX, (0..TRAIL_VERTICES as u32).collect::<Vec<u32>>());
    mesh.insert_indices(Indices::U16(smooth::trail_indices(TRAIL_POINTS)));
    mesh
}

/// The level's ribbons with its racers (`RibbonTrail::Init` 0x8294CCC0 makes each racer's render object with its pool
/// entity): the effect's states and fade read, one render object per pool entity, hidden until its record shows, and
/// the pipeline drawn once at the start (`render::warm_up`; the frame buffer holds no point yet, so nothing shows).
// PORT(choice): every ribbon draws one static mesh (the vertices' numbers 0…3071 and the 511 segments' 18 396 indices
// of a trail's 512 points) with its frame in one storage buffer of four fixed frames (147 488 bytes each:
// ribbonColour, the point count, 3072 vertices of 0x30 bytes), which the render world overwrites in place with one
// write a frame; the vertex shader folds the segments past the last point into zero-area triangles. A mesh rebuilt as
// a Bevy asset each frame cost the race on Sentinel (four ribbons of the console's 128 points) 0.38 ms a frame, 0.16 ms
// of it re-allocating the mesh and 0.1 ms its re-extraction, bounds and re-specialisation; the console filled one of
// two dynamic 768-vertex buffers per ribbon each frame, swapped them and drew the first 12 (n − 1) triangles of its
// static index buffer of 127 segments (0x82FC82A8, 0x82FC8810).
fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<RibbonMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    (post, root): (Option<Res<crate::post::PostSettings>>, Option<Res<crate::lighting::BigRoot>>),
    mut followed: ResMut<FollowedHooks<RibbonMaterial>>,
) {
    // the frame cost's comparison (`SSX_RIBBONS=off`): neither stepped nor drawn
    if crate::post::env_is("SSX_RIBBONS", "off") {
        info!("ribbons: off (SSX_RIBBONS)");
        return;
    }
    let (states, fade) = match load_states().and_then(|s| Ok((s, load_fade()?))) {
        Ok(x) => x,
        Err(e) => {
            warn!("ribbons: the ribbon effect: {e:#}; the racers' ribbons are not drawn");
            return;
        }
    };
    let ldr = post.is_some();
    let mesh = meshes.add(tube_mesh());
    let mut frames = ShaderBuffer::with_size((RACER_POOL * FRAME_BYTES) as u64, RenderAssetUsages::default());
    frames.buffer_usage = BufferUsages::STORAGE | BufferUsages::COPY_DST;
    frames.label = "ribbon frames".into();
    let frames = buffers.add(frames);
    // a package's `[shaders] ribbon` (`content.md` §15.14), followed as the content changes
    let hook = root.map(|r| HookSource::ribbon(ssx_assets::content::GameContent::of(&r.0)));
    let hook_wanted = hook.as_ref().and_then(|h| h.found.wanted.clone());
    let mut drawn = Vec::with_capacity(RACER_POOL);
    let mut racers = Vec::with_capacity(RACER_POOL);
    for k in 0..RACER_POOL {
        let params = RibbonParams { fade, racer: k as u32 };
        let material = materials.add(RibbonMaterial {
            params,
            frames: frames.clone(),
            states,
            ldr,
            hook: None,
            hook_wanted: hook_wanted.clone(),
            hook_epoch: 0,
        });
        drawn.push(material.id());
        if k == 0 {
            commands.spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.clone()),
                NotShadowCaster,
                crate::warm_up::draw(),
            ));
        }
        let entity = commands
            .spawn((
                Name::new(format!("ribbon {k}")),
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material),
                Transform::IDENTITY,
                Visibility::Hidden,
                NoFrustumCulling,
                NotShadowCaster,
            ))
            .id();
        let trail = TrailTube::new(ribbon::hexagon());
        racers.push(RibbonObject { entity, trail, vertices: Vec::with_capacity(TRAIL_VERTICES) });
    }
    if let Some(hook) = &hook {
        followed.add("ribbons", hook, drawn);
    }
    commands.insert_resource(Ribbons { racers });
    commands.insert_resource(RibbonDraws::default());
    let bytes = vec![0; RACER_POOL * FRAME_BYTES];
    commands.insert_resource(RibbonFrames { buffer: frames.id(), bytes, end: 0 });
}

/// Per racer its tube for this frame (`RibbonRenderObj`'s draw slot 0x82FC8CE8: nothing while the record's visible
/// byte is 0; the geometry 0x82FC8810, nothing for fewer than two points) through its trail's points, seen from the
/// drawn game camera (`gCameraPos` of the view), with the record's `ribbonColour`: its frame for the render world
/// ([`RibbonFrames`]) and its entity shown, or hidden.
fn build(
    ribbons: Option<ResMut<Ribbons>>,
    draws: Option<Res<RibbonDraws>>,
    frames: Option<ResMut<RibbonFrames>>,
    cameras: Query<(&Camera, &GlobalTransform), ssx_bevy_core::model_view::GameCamera3d>,
    mut shown: Query<&mut Visibility>,
) {
    let (Some(mut ribbons), Some(draws), Some(mut frames)) = (ribbons, draws, frames) else { return };
    frames.end = 0;
    let eye = cameras.iter().find(|(c, _)| c.is_active).map(|(_, t)| t.translation());
    for (k, object) in ribbons.racers.iter_mut().enumerate() {
        let record = draws.racers.get(k).and_then(Option::as_ref);
        let drawn = record.filter(|d| d.visible && d.points.len() > 1).zip(eye);
        if let Ok(mut v) = shown.get_mut(object.entity) {
            v.set_if_neq(if drawn.is_some() { Visibility::Visible } else { Visibility::Hidden });
        }
        if let Some((d, eye)) = drawn {
            object.trail.build(&d.points, eye, &mut object.vertices);
            frames.write(k, d.colour, d.points.len(), &object.vertices);
        }
    }
}

/// The main world's frames up to their end into the render world's [`RibbonFrames`] (its allocation kept).
fn extract_frames(mut out: ResMut<RibbonFrames>, frames: Extract<Option<Res<RibbonFrames>>>) {
    let out = &mut *out;
    out.bytes.clear();
    out.end = 0;
    let Some(frames) = frames.as_ref() else { return };
    out.buffer = frames.buffer;
    out.bytes.extend_from_slice(&frames.bytes[..frames.end]);
    out.end = frames.end;
}

/// The drawn racers' frames into the buffer, in place, with one write (it lands before this frame's draws).
fn write_frames(frames: Res<RibbonFrames>, buffers: Res<RenderAssets<GpuShaderBuffer>>, queue: Res<RenderQueue>) {
    if frames.end > 0
        && let Some(gpu) = buffers.get(frames.buffer)
    {
        queue.write_buffer(&gpu.buffer, 0, &frames.bytes[..frames.end]);
    }
}

/// The shaders of this module, registered as the game embeds them: at its build (below), and through the shell's
/// `hooks::shaders::embed` for the shader hooks' check (`ssx-shader-check`), which composes them without a game.
pub fn embed_shaders(app: &mut App) {
    crate::embed_asset(app, "ssx_bevy/render/ribbon/ribbon.wesl", include_bytes!("ribbon/ribbon.wesl"));
}

/// Registers the ribbons' spawn (at `LevelStartup`, with the level's racers), their frame and its write.
pub fn register(app: &mut App) {
    embed_shaders(app);
    app.add_plugins(MaterialPlugin::<RibbonMaterial>::default())
        .init_resource::<FollowedHooks<RibbonMaterial>>()
        .add_systems(
            bevy::prelude::Update,
            (follow_content::<RibbonMaterial>, runtime::follow_hooks::<RibbonMaterial>).chain(),
        )
        .add_systems(
            ssx_bevy_core::level_scope::LevelStartup,
            spawn.run_if(bevy::prelude::resource_exists::<ssx_bevy_core::ride_shared::RideBotsPending>),
        )
        // the camera as drawn, before the visibility is decided
        .add_systems(
            PostUpdate,
            build.after(bevy::transform::TransformSystems::Propagate).before(VisibilitySystems::VisibilityPropagate),
        );
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app
            .init_resource::<RibbonFrames>()
            .add_systems(ExtractSchedule, extract_frames)
            .add_systems(Render, write_frames.in_set(RenderSystems::PrepareResources));
    }
    ssx_bevy_core::level_scope::scoped::<Ribbons>(app);
    ssx_bevy_core::level_scope::scoped::<RibbonDraws>(app);
    ssx_bevy_core::level_scope::scoped::<RibbonFrames>(app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::Vec3;
    use ssx_physics::session::bots::ribbon::smooth::TrailPoint;

    fn floats(bytes: &[u8], at: usize) -> [f32; 4] {
        std::array::from_fn(|i| f32::from_le_bytes(bytes[at + 4 * i..at + 4 * i + 4].try_into().expect("4 bytes")))
    }

    /// The trail's tube through `n` points 10 m apart along z, 0.1 s apart, seen from 500 m above.
    fn tube(n: usize) -> Vec<TubeVertex> {
        let points: Vec<TrailPoint> = (0..n)
            .map(|i| TrailPoint { position: Vec3::new(0.0, 0.0, 10.0 * i as f32), time: 0.1 * i as f32 })
            .collect();
        smooth::trail_tube(&points, Vec3::new(0.0, 500.0, 0.0), &ribbon::hexagon())
    }

    #[test]
    fn a_frame_holds_the_colour_the_count_and_six_vertices_a_point() {
        let vertices = tube(3);
        let colour = Vec4::new(0.953, 0.722, 0.020, 0.5);
        let mut out = vec![0xAB; FRAME_BYTES];
        assert_eq!(write_frame(&mut out, colour, 3, &vertices), FRAME_HEAD + 18 * VERTEX_BYTES);
        assert_eq!(floats(&out, 0), colour.to_array());
        assert_eq!(u32::from_le_bytes(out[16..20].try_into().expect("4 bytes")), 3);
        assert!(out[20..FRAME_HEAD].iter().all(|&b| b == 0), "the pad");
        for (i, v) in vertices.iter().enumerate() {
            let at = FRAME_HEAD + i * VERTEX_BYTES;
            assert_eq!(floats(&out, at), v.position.extend(1.0).to_array());
            assert_eq!(floats(&out, at + 16), v.direction.extend(0.0).to_array());
            assert_eq!(floats(&out, at + 32), v.colour.to_array());
        }
        assert!(out[FRAME_HEAD + 18 * VERTEX_BYTES..].iter().all(|&b| b == 0xAB), "the rest untouched");
    }

    #[test]
    fn a_frame_fits_its_place() {
        // a tube of more points than a frame holds (a caller's slip) is cut at the frame's end
        let vertices = tube(TRAIL_POINTS + 5);
        let mut out = vec![0; FRAME_BYTES];
        assert_eq!(write_frame(&mut out, Vec4::ONE, TRAIL_POINTS + 5, &vertices), FRAME_BYTES);
        assert_eq!(u32::from_le_bytes(out[16..20].try_into().expect("4 bytes")) as usize, TRAIL_POINTS);
        assert_eq!(FRAME_BYTES, 147_488);
        assert_eq!(FRAME_BYTES % 16, 0, "the frames' stride keeps the vertices' alignment");
    }

    #[test]
    fn the_tube_mesh_numbers_every_vertex_and_indexes_all_segments() {
        let mesh = tube_mesh();
        assert_eq!(mesh.count_vertices(), TRAIL_VERTICES);
        let Some(Indices::U16(i)) = mesh.indices() else { panic!("16-bit indices") };
        assert_eq!(i.len(), (TRAIL_POINTS - 1) * SIDES * 6);
        assert_eq!(usize::from(*i.iter().max().expect("an index")), TRAIL_VERTICES - 1);
    }

    #[test]
    fn each_racer_writes_its_own_frame_and_the_write_ends_after_the_last_drawn() {
        let mut f = RibbonFrames { bytes: vec![0; RACER_POOL * FRAME_BYTES], ..Default::default() };
        let vertices = tube(2);
        f.write(2, Vec4::ONE, 2, &vertices);
        assert_eq!(f.end, 2 * FRAME_BYTES + FRAME_HEAD + 12 * VERTEX_BYTES);
        f.write(0, Vec4::splat(0.5), 2, &vertices);
        assert_eq!(f.end, 2 * FRAME_BYTES + FRAME_HEAD + 12 * VERTEX_BYTES, "racer 0 lies before racer 2");
        assert_eq!(floats(&f.bytes, 0), [0.5; 4]);
        assert_eq!(floats(&f.bytes, 2 * FRAME_BYTES), [1.0; 4]);
        f.write(RACER_POOL, Vec4::ONE, 2, &vertices);
        assert_eq!(f.end, 2 * FRAME_BYTES + FRAME_HEAD + 12 * VERTEX_BYTES, "no racer past the pool");
    }
}
