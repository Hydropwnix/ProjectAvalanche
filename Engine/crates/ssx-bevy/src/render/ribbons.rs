use bevy::asset::{AssetId, RenderAssetUsages, embedded_asset};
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
use ssx_physics::session::bots::ribbon::smooth::{self, TRAIL_POINTS, TRAIL_VERTICES, TrailDraw, TrailTube};
use ssx_physics::session::bots::ribbon::{self, RECORD_POINTS, RibbonRecord, SIDES, TubeBuilder, TubeVertex, VERTICES};

use crate::render::fx_states;
use crate::render::hooks::follow::{FollowedHooks, FollowedMaterial, HookSource, follow_content};
use crate::render::hooks::runtime::{self, HookedMaterial, PipelineEntries};
use crate::render::objects::material::{LDR_FRAME_FORMAT, LDR_POST_PARTICLES_LABEL};

const SHADER_PATH: &str = "embedded://ssx_bevy/render/ribbon/ribbon.wesl";
const EFFECT: &str = "ribbon";
const TECHNIQUE: &str = "translucent";

const FRAME_HEAD: usize = 32;
const VERTEX_BYTES: usize = 48;
const FRAME_BYTES: usize = FRAME_HEAD + VERTICES * VERTEX_BYTES;
const TRAIL_FRAME_BYTES: usize = FRAME_HEAD + TRAIL_VERTICES * VERTEX_BYTES;

pub const ATTRIBUTE_RIBBON_VERTEX: MeshVertexAttribute =
    MeshVertexAttribute::new("RibbonVertex", 0x8219_F1D8, VertexFormat::Uint32);

#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct RibbonParams {
    pub fade: Vec4,
    pub racer: u32,
    pub capacity: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RibbonStates {
    pub cull: Option<Face>,
    pub depth: CompareFunction,
    pub depth_write: bool,
    pub blend: Option<BlendState>,
}

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
#[bind_group_data(RibbonPipelineKey)]
pub struct RibbonMaterial {
    #[uniform(0)]
    pub params: RibbonParams,
    #[storage(1, read_only, visibility(vertex))]
    pub frames: Handle<ShaderBuffer>,
    pub states: RibbonStates,
    pub ldr: bool,
    pub hook: Option<u64>,
    pub hook_wanted: Option<(u64, String)>,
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

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[ATTRIBUTE_RIBBON_VERTEX.at_shader_location(0)])?];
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

fn load_fade() -> anyhow::Result<Vec4> {
    let start = fx_states::param_default(EFFECT, "distanceFadeStart")?[0];
    let end = fx_states::param_default(EFFECT, "distanceFadeEnd")?[0];
    Ok(Vec4::new(start, end, 0.0, 0.0))
}

#[derive(Resource, Default)]
pub struct RibbonDraws {
    pub racers: Vec<Option<RibbonDraw>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RibbonDraw {
    Console(RibbonRecord),
    Smooth(TrailDraw),
}

impl RibbonDraw {
    fn shown(&self) -> bool {
        match self {
            RibbonDraw::Console(d) => d.visible && d.points.len() > 1,
            RibbonDraw::Smooth(d) => d.visible && d.points.len() > 1,
        }
    }
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SmoothTrails(pub bool);

struct RibbonObject {
    entity: Entity,
    tube: TubeBuilder,
    trail: TrailTube,
    vertices: Vec<TubeVertex>,
}

#[derive(Resource)]
pub struct Ribbons {
    racers: Vec<RibbonObject>,
    smooth: bool,
}

impl Ribbons {
    pub fn smooth(&self) -> bool {
        self.smooth
    }
}

#[derive(Resource)]
pub struct RibbonFrames {
    buffer: AssetId<ShaderBuffer>,
    bytes: Vec<u8>,
    end: usize,
    frame_bytes: usize,
}

impl Default for RibbonFrames {
    fn default() -> Self {
        RibbonFrames { buffer: AssetId::default(), bytes: Vec::new(), end: 0, frame_bytes: FRAME_BYTES }
    }
}

impl RibbonFrames {
    fn write(&mut self, k: usize, colour: Vec4, points: usize, vertices: &[TubeVertex]) {
        let at = k * self.frame_bytes;
        if let Some(out) = self.bytes.get_mut(at..at + self.frame_bytes) {
            self.end = self.end.max(at + write_frame(out, colour, points, vertices));
        }
    }
}

fn put_floats(out: &mut [u8; 16], v: [f32; 4]) {
    for (bytes, x) in out.as_chunks_mut::<4>().0.iter_mut().zip(v) {
        *bytes = x.to_le_bytes();
    }
}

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

fn tube_mesh() -> Mesh {
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(ATTRIBUTE_RIBBON_VERTEX, (0..VERTICES as u32).collect::<Vec<u32>>());
    mesh.insert_indices(Indices::U16(ribbon::tube_indices(RECORD_POINTS)));
    mesh
}

fn trail_mesh() -> Mesh {
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(ATTRIBUTE_RIBBON_VERTEX, (0..TRAIL_VERTICES as u32).collect::<Vec<u32>>());
    mesh.insert_indices(Indices::U16(smooth::trail_indices(TRAIL_POINTS)));
    mesh
}

// PORT(choice): every ribbon draws one static mesh (the vertices' numbers 0…767 and the tube's 127 segments' 4572
// indices) with its frame in one storage buffer of four fixed frames (36 896 bytes each: ribbonColour, the point
// count, 768 vertices of 0x30 bytes), which the render world overwrites in place with one write a frame; the vertex
// shader folds the segments past the last point into zero-area triangles. A mesh rebuilt as a Bevy asset each frame
// cost the race on Sentinel (four ribbons) 0.38 ms a frame, 0.16 ms of it re-allocating the mesh and 0.1 ms its
// re-extraction, bounds and re-specialisation; the console filled one of two dynamic 768-vertex buffers per ribbon
// each frame, swapped them and drew the first 12 (n − 1) triangles of its static index buffer (0x82FC82A8,
// 0x82FC8810). With the switch `smooth_trails` (taken at the spawn: the level's trails are all smooth or none) the mesh
// numbers 3072 vertices with 511 segments' 18 396 indices and the frames hold 3072 vertices (147 488 bytes).
fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<RibbonMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    (post, root): (Option<Res<crate::render::post::PostSettings>>, Option<Res<crate::render::lighting::BigRoot>>),
    mut followed: ResMut<FollowedHooks<RibbonMaterial>>,
    trails: Option<Res<SmoothTrails>>,
) {
    if crate::render::post::env_is("SSX_RIBBONS", "off") {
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
    let smooth = trails.is_some_and(|t| t.0);
    let (capacity, frame_bytes, mesh) = match smooth {
        true => (TRAIL_POINTS, TRAIL_FRAME_BYTES, trail_mesh()),
        false => (RECORD_POINTS, FRAME_BYTES, tube_mesh()),
    };
    if smooth {
        info!("ribbons: smooth trails (the switch smooth_trails; the console's trails off)");
    }
    let mesh = meshes.add(mesh);
    let mut frames = ShaderBuffer::with_size((RACER_POOL * frame_bytes) as u64, RenderAssetUsages::default());
    frames.buffer_usage = BufferUsages::STORAGE | BufferUsages::COPY_DST;
    frames.label = "ribbon frames".into();
    let frames = buffers.add(frames);
    let hook = root.map(|r| HookSource::ribbon(ssx_assets::content::GameContent::of(&r.0)));
    let hook_wanted = hook.as_ref().and_then(|h| h.found.wanted.clone());
    let mut drawn = Vec::with_capacity(RACER_POOL);
    let mut racers = Vec::with_capacity(RACER_POOL);
    for k in 0..RACER_POOL {
        let params = RibbonParams { fade, racer: k as u32, capacity: capacity as u32 };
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
                crate::render::warm_up::draw(),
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
        let (tube, trail) = (TubeBuilder::new(ribbon::hexagon()), TrailTube::new(ribbon::hexagon()));
        racers.push(RibbonObject { entity, tube, trail, vertices: Vec::with_capacity(SIDES * capacity) });
    }
    if let Some(hook) = &hook {
        followed.add("ribbons", hook, drawn);
    }
    commands.insert_resource(Ribbons { racers, smooth });
    commands.insert_resource(RibbonDraws::default());
    let bytes = vec![0; RACER_POOL * frame_bytes];
    commands.insert_resource(RibbonFrames { buffer: frames.id(), bytes, end: 0, frame_bytes });
}

fn build(
    ribbons: Option<ResMut<Ribbons>>,
    draws: Option<Res<RibbonDraws>>,
    frames: Option<ResMut<RibbonFrames>>,
    cameras: Query<(&Camera, &GlobalTransform), crate::model_view::GameCamera3d>,
    mut shown: Query<&mut Visibility>,
) {
    let (Some(mut ribbons), Some(draws), Some(mut frames)) = (ribbons, draws, frames) else { return };
    frames.end = 0;
    let eye = cameras.iter().find(|(c, _)| c.is_active).map(|(_, t)| t.translation());
    for (k, object) in ribbons.racers.iter_mut().enumerate() {
        let record = draws.racers.get(k).and_then(Option::as_ref);
        let drawn = record.filter(|d| d.shown()).zip(eye);
        if let Ok(mut v) = shown.get_mut(object.entity) {
            v.set_if_neq(if drawn.is_some() { Visibility::Visible } else { Visibility::Hidden });
        }
        match drawn {
            Some((RibbonDraw::Console(d), eye)) => {
                object.tube.build(&d.points, eye, &mut object.vertices);
                frames.write(k, d.colour, d.points.len(), &object.vertices);
            }
            Some((RibbonDraw::Smooth(d), eye)) => {
                object.trail.build(&d.points, eye, &mut object.vertices);
                frames.write(k, d.colour, d.points.len(), &object.vertices);
            }
            None => {}
        }
    }
}

fn extract_frames(mut out: ResMut<RibbonFrames>, frames: Extract<Option<Res<RibbonFrames>>>) {
    let out = &mut *out;
    out.bytes.clear();
    out.end = 0;
    let Some(frames) = frames.as_ref() else { return };
    out.buffer = frames.buffer;
    out.bytes.extend_from_slice(&frames.bytes[..frames.end]);
    out.end = frames.end;
}

fn write_frames(frames: Res<RibbonFrames>, buffers: Res<RenderAssets<GpuShaderBuffer>>, queue: Res<RenderQueue>) {
    if frames.end > 0
        && let Some(gpu) = buffers.get(frames.buffer)
    {
        queue.write_buffer(&gpu.buffer, 0, &frames.bytes[..frames.end]);
    }
}

pub(crate) fn embed_shaders(app: &mut App) {
    embedded_asset!(app, "ribbon/ribbon.wesl");
}

pub fn register(app: &mut App) {
    embed_shaders(app);
    app.add_plugins(MaterialPlugin::<RibbonMaterial>::default())
        .init_resource::<FollowedHooks<RibbonMaterial>>()
        .init_resource::<SmoothTrails>()
        .add_systems(
            bevy::prelude::Update,
            (follow_content::<RibbonMaterial>, runtime::follow_hooks::<RibbonMaterial>).chain(),
        )
        .add_systems(
            crate::shell::level::LevelStartup,
            spawn.run_if(bevy::prelude::resource_exists::<crate::ride::bots::PendingBots>),
        )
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
    crate::shell::level::scoped::<Ribbons>(app);
    crate::shell::level::scoped::<RibbonDraws>(app);
    crate::shell::level::scoped::<RibbonFrames>(app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::Vec3;

    fn floats(bytes: &[u8], at: usize) -> [f32; 4] {
        std::array::from_fn(|i| f32::from_le_bytes(bytes[at + 4 * i..at + 4 * i + 4].try_into().expect("4 bytes")))
    }

    #[test]
    fn a_frame_holds_the_colour_the_count_and_six_vertices_a_point() {
        let points = [Vec3::ZERO, Vec3::new(0.0, 0.0, 10.0), Vec3::new(0.0, 0.0, 20.0)];
        let vertices = ribbon::tube(&points, Vec3::new(0.0, 500.0, 0.0), &ribbon::hexagon());
        let colour = Vec4::new(0.953, 0.722, 0.020, 0.5);
        let mut out = vec![0xAB; FRAME_BYTES];
        assert_eq!(write_frame(&mut out, colour, points.len(), &vertices), FRAME_HEAD + 18 * VERTEX_BYTES);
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
        let points: Vec<Vec3> = (0..RECORD_POINTS + 5).map(|i| Vec3::new(0.0, 0.0, i as f32)).collect();
        let vertices = ribbon::tube(&points, Vec3::new(0.0, 500.0, 0.0), &ribbon::hexagon());
        let mut out = vec![0; FRAME_BYTES];
        assert_eq!(write_frame(&mut out, Vec4::ONE, points.len(), &vertices), FRAME_BYTES);
        assert_eq!(u32::from_le_bytes(out[16..20].try_into().expect("4 bytes")) as usize, RECORD_POINTS);
        assert_eq!(FRAME_BYTES % 16, 0, "the frames' stride keeps the vertices' alignment");
    }

    #[test]
    fn the_tube_mesh_numbers_the_console_vertices_and_indexes_all_segments() {
        let mesh = tube_mesh();
        assert_eq!(mesh.count_vertices(), VERTICES);
        let Some(Indices::U16(i)) = mesh.indices() else { panic!("16-bit indices") };
        assert_eq!(i.len(), (RECORD_POINTS - 1) * SIDES * 6);
        assert_eq!(usize::from(*i.iter().max().expect("an index")), VERTICES - 1);
    }

    #[test]
    fn each_racer_writes_its_own_frame_and_the_write_ends_after_the_last_drawn() {
        let mut f = RibbonFrames { bytes: vec![0; RACER_POOL * FRAME_BYTES], ..Default::default() };
        let points = [Vec3::ZERO, Vec3::new(0.0, 0.0, 10.0)];
        let vertices = ribbon::tube(&points, Vec3::new(0.0, 500.0, 0.0), &ribbon::hexagon());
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
