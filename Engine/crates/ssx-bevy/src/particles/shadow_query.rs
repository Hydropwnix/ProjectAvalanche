use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use bevy::asset::embedded_asset;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    AsBindGroup, Buffer, BufferDescriptor, BufferUsages, CommandEncoderDescriptor, CompareFunction, MapMode, PollType,
    RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::render::renderer::{RenderDevice, RenderGraph, RenderGraphSystems, RenderQueue};
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer, ShaderBufferData};
use bevy::render::{Extract, ExtractSchedule, GpuResourceAppExt, MainWorld, RenderApp};
use bevy::shader::ShaderRef;
use wgpu::SubmissionIndex;

use crate::render::post::GamePostCamera;
use crate::ride::Ride;

const SHADER_PATH: &str = "embedded://ssx_bevy/particles/shadow_query.wesl";
const QUAD_DISTANCE: f32 = 0.6;
const QUAD_HALF: f32 = 0.01;
const RESULT_BYTES: u64 = 16;

#[derive(Resource, Clone, Copy, Debug)]
pub struct PlayerShadowQuery {
    pub value: f32,
    pub readbacks: u64,
    pub cascade: f32,
    pub margin: f32,
}

impl Default for PlayerShadowQuery {
    fn default() -> Self {
        Self { value: 1.0, readbacks: 0, cascade: -1.0, margin: 0.0 }
    }
}

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct ShadowQueryMaterial {
    #[storage(0, read_only, visibility(fragment))]
    pub point: Handle<ShaderBuffer>,
    #[storage(1, visibility(fragment))]
    pub result: Handle<ShaderBuffer>,
}

impl Material for ShadowQueryMaterial {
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
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
            depth.depth_compare = Some(CompareFunction::Always);
        }
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

pub(crate) fn embed_shaders(app: &mut App) {
    embedded_asset!(app, "shadow_query.wesl");
}

pub fn plugin(app: &mut App) {
    embed_shaders(app);
    app.add_plugins(MaterialPlugin::<ShadowQueryMaterial>::default())
        .init_resource::<PlayerShadowQuery>()
        .init_resource::<AdvancedFrames>()
        .add_systems(Update, (spawn_query, set_point, count_frame));
    crate::shell::level::scoped::<QueryMaterial>(app);
    let Some(render) = app.get_sub_app_mut(RenderApp) else { return };
    render
        .insert_resource(QueryLog(crate::render::post::env_is("SSX_SHADOW_QUERY_LOG", "on")))
        .init_resource::<QueryTarget>()
        .init_gpu_resource::<Slots>()
        .add_systems(ExtractSchedule, (extract_target, take_reading.ambiguous_with_all().after(extract_target)))
        .add_systems(RenderGraph, copy_result.in_set(RenderGraphSystems::Finish).after(RenderGraphSystems::Submit));
}

#[derive(Resource)]
struct QueryMaterial {
    point: Handle<ShaderBuffer>,
    result: Handle<ShaderBuffer>,
}

#[derive(Resource)]
struct QueryLog(bool);

fn spawn_query(
    mut commands: Commands,
    existing: Option<Res<QueryMaterial>>,
    cameras: Query<Entity, With<GamePostCamera>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ShadowQueryMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    if existing.is_some() {
        return;
    }
    let Some(camera) = cameras.iter().next() else { return };
    let mut buffer = ShaderBuffer::from(vec![Vec4::new(1.0, 0.0, 0.0, 0.0)]);
    buffer.buffer_usage |= BufferUsages::COPY_SRC;
    let result = buffers.add(buffer);
    let point = buffers.add(ShaderBuffer::from(vec![Vec4::ZERO]));
    let material = materials.add(ShadowQueryMaterial { point: point.clone(), result: result.clone() });
    let quad = meshes.add(Rectangle::new(2.0 * QUAD_HALF, 2.0 * QUAD_HALF));
    commands.spawn((
        Name::new("player shadow query"),
        Mesh3d(quad),
        MeshMaterial3d(material),
        Transform::from_xyz(0.0, 0.0, -QUAD_DISTANCE),
        NotShadowCaster,
        NotShadowReceiver,
        ChildOf(camera),
    ));
    commands.insert_resource(QueryMaterial { point, result });
}

fn set_point(ride: Option<Res<Ride>>, handle: Option<Res<QueryMaterial>>, mut buffers: ResMut<Assets<ShaderBuffer>>) {
    let Some(handle) = handle else { return };
    let point = ride.map_or(Vec4::ZERO, |r| r.render.traj.extend(1.0));
    // PORT(choice): the point is a buffer of its own that the material binds, written in place when it moves (the same
    // 16 bytes, so Bevy's `GpuShaderBuffer` writes the GPU buffer it has and the material stays as it is). As a uniform
    // of the material, every frame of a moving rider changed the material: Bevy made its bind group again (0.08 ms a
    // frame in the render world; Mount Eddie, `--benchmark`, traced) and flagged its entity for specialising again
    // (`AssetChanged` in `check_entities_needing_specialization`, which runs every frame either way). Now that
    // preparation is 0.01 ms a frame and the buffers' 0.01 more. The shader reads the point in the same frame either
    // way: the buffer's write is queued in the frame's `PrepareAssets`, before the frame's passes are submitted. Bind
    // groups and wgpu's buffers are the port's renderer; the console's query (0x82FBB620) has neither.
    let Some(buffer) = buffers.get(&handle.point) else { return };
    if let ShaderBufferData::Initialized { data, .. } = &buffer.data
        && read_vec4(data.as_slice()) == Some(point)
    {
        return;
    }
    if let Some(mut buffer) = buffers.get_mut(&handle.point) {
        buffer.clear();
        buffer.extend_from_slice(&[point]);
    }
}

fn read_vec4(bytes: &[u8]) -> Option<Vec4> {
    let words: &[u8; 16] = bytes.try_into().ok()?;
    let (words, _) = words.as_chunks::<4>();
    Some(Vec4::from_array(std::array::from_fn(|i| f32::from_le_bytes(words[i]))))
}

#[derive(Resource, Default)]
pub struct AdvancedFrames(u64);

fn count_frame(time: Res<Time<Virtual>>, mut frames: ResMut<AdvancedFrames>) {
    if !time.delta().is_zero() {
        frames.0 += 1;
    }
}

const READ_LATENCY: u64 = 2;

#[derive(Resource, Default)]
struct QueryTarget {
    id: Option<AssetId<ShaderBuffer>>,
    frame: u64,
}

fn extract_target(
    mut target: ResMut<QueryTarget>,
    material: Extract<Option<Res<QueryMaterial>>>,
    frames: Extract<Res<AdvancedFrames>>,
) {
    target.id = material.as_ref().map(|m| m.result.id());
    target.frame = frames.0;
}

#[derive(Default, Debug)]
enum Map {
    #[default]
    Idle,
    Waiting,
    Answered(Result<Vec4, String>),
}

fn take_answer(map: &Mutex<Map>) -> Option<Result<Vec4, String>> {
    let mut map = map.lock().unwrap_or_else(PoisonError::into_inner);
    match std::mem::take(&mut *map) {
        Map::Waiting => {
            *map = Map::Waiting;
            None
        }
        Map::Answered(got) => Some(got),
        Map::Idle => Some(Err("the slot was never mapped".into())),
    }
}

struct Slot {
    buffer: Buffer,
    map: Arc<Mutex<Map>>,
}

impl Slot {
    fn new(device: &RenderDevice) -> Self {
        let buffer = device.create_buffer(&BufferDescriptor {
            label: Some("ssx_shadow_query_read"),
            size: RESULT_BYTES,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Slot { buffer, map: Arc::default() }
    }
}

struct Copied<S> {
    frame: u64,
    id: AssetId<ShaderBuffer>,
    slot: usize,
    submission: S,
}

fn queue_copy<S>(copies: &mut VecDeque<Copied<S>>, copy: Copied<S>) {
    if copies.back().is_some_and(|last| last.frame == copy.frame) {
        copies.pop_back();
    }
    copies.push_back(copy);
}

fn due<S>(copies: &mut VecDeque<Copied<S>>, now: u64) -> Option<Copied<S>> {
    let n = copies.iter().take_while(|c| c.frame + READ_LATENCY <= now).count();
    copies.drain(..n).last()
}

#[derive(Resource, Default)]
struct Slots {
    slots: Vec<Slot>,
    copies: VecDeque<Copied<SubmissionIndex>>,
}

impl Slots {
    fn free(&self, index: usize) -> bool {
        !self.copies.iter().any(|c| c.slot == index)
            && !matches!(*self.slots[index].map.lock().unwrap_or_else(PoisonError::into_inner), Map::Waiting)
    }
}

// PORT(choice): the frame reads the query drawn two frames of the advancing virtual clock before it, and waits for
// its copy's submission when the GPU has not finished it (`PollType::Wait`: 3 of 440 reads in five rides, 458 to
// 997 µs). Two, as the next frame's extract runs as soon as the frame before is submitted, before the GPU has drawn
// it: one would wait for the GPU in every frame. It took the newest result the device's polling had delivered, drawn
// one or two frames before as the GPU's timing fell (117 and 321 of the 445 advancing frames of those rides, none in
// 7), so the same fixed-clock ride (alps0101 drop 1, 90 steps) stamped its spray with other shadows from run to run. A
// paused or held frame does not count: it draws the state of the frame before it. The console's render object
// (0x82FBC200) read the result in the first frame whose check found the fence after the previous query passed
// (0x82A7E790 → 0x8232C2C0), then drew the next query and set a new fence (0x82A7E750), one query in flight; the port
// draws one every frame in wgpu's pipelined renderer and reads it through a buffer map.
fn take_reading(
    mut main: ResMut<MainWorld>,
    mut slots: ResMut<Slots>,
    target: Res<QueryTarget>,
    device: Res<RenderDevice>,
    log: Res<QueryLog>,
    mut said: Local<bool>,
) {
    let Some(copy) = due(&mut slots.copies, target.frame) else { return };
    let Some(slot) = slots.slots.get(copy.slot) else { return };
    let got = match take_answer(&slot.map) {
        Some(got) => got,
        None => match device.poll(PollType::Wait { submission_index: Some(copy.submission), timeout: None }) {
            Ok(_) => take_answer(&slot.map).unwrap_or_else(|| Err("the map had not answered after its wait".into())),
            Err(e) => Err(e.to_string()),
        },
    };
    let v = match got {
        Ok(v) => v,
        Err(e) => {
            if !*said {
                *said = true;
                warn!("player shadow query: a read-back failed ({e}); the value read before stays");
            }
            return;
        }
    };
    if main.get_resource::<QueryMaterial>().is_none_or(|m| m.result.id() != copy.id) {
        return;
    }
    let Some(mut q) = main.get_resource_mut::<PlayerShadowQuery>() else { return };
    (q.value, q.readbacks, q.cascade, q.margin) = (v.x, q.readbacks + 1, v.z, v.w);
    if log.0 && q.readbacks % 30 == 1 {
        info!("player shadow query: {:.3} (point valid {}, read-back {})", v.x, v.y, q.readbacks);
    }
}

fn copy_result(
    mut slots: ResMut<Slots>,
    target: Res<QueryTarget>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    let Some(id) = target.id else { return };
    let Some(src) = buffers.get(id) else { return };
    let index = match (0..slots.slots.len()).find(|&i| slots.free(i)) {
        Some(index) => index,
        None => {
            slots.slots.push(Slot::new(&device));
            slots.slots.len() - 1
        }
    };
    let slot = &slots.slots[index];
    *slot.map.lock().unwrap_or_else(PoisonError::into_inner) = Map::Waiting;
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor { label: Some("ssx_shadow_query_copy") });
    encoder.copy_buffer_to_buffer(&src.buffer, 0, &slot.buffer, 0, RESULT_BYTES);
    let submission = queue.submit([encoder.finish()]);
    let (buffer, map) = (slot.buffer.clone(), slot.map.clone());
    slot.buffer.slice(..).map_async(MapMode::Read, move |mapped| {
        let got = match mapped {
            Ok(()) => {
                let value = buffer.slice(..).get_mapped_range().map(|view| read_vec4(&view));
                buffer.unmap();
                match value {
                    Ok(Some(v)) => Ok(v),
                    Ok(None) => Err(format!("the mapped range is not {RESULT_BYTES} bytes")),
                    Err(e) => Err(e.to_string()),
                }
            }
            Err(e) => Err(e.to_string()),
        };
        *map.lock().unwrap_or_else(PoisonError::into_inner) = Map::Answered(got);
    });
    queue_copy(&mut slots.copies, Copied { frame: target.frame, id, slot: index, submission });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(frame: u64, slot: usize) -> Copied<()> {
        Copied { frame, id: AssetId::default(), slot, submission: () }
    }

    fn frames(copies: &VecDeque<Copied<()>>) -> Vec<(u64, usize)> {
        copies.iter().map(|c| (c.frame, c.slot)).collect()
    }

    #[test]
    fn a_frame_reads_the_query_drawn_two_advancing_frames_before_it() {
        let mut copies = VecDeque::new();
        for (frame, slot) in [(1, 0), (2, 1), (3, 2)] {
            queue_copy(&mut copies, copy(frame, slot));
        }
        assert_eq!(due(&mut copies, 2).map(|c| c.frame), None);
        assert_eq!(due(&mut copies, 3).map(|c| (c.frame, c.slot)), Some((1, 0)));
        assert_eq!(frames(&copies), [(2, 1), (3, 2)]);
        assert_eq!(due(&mut copies, 3).map(|c| c.frame), None);
        queue_copy(&mut copies, copy(4, 0));
        assert_eq!(due(&mut copies, 6).map(|c| (c.frame, c.slot)), Some((4, 0)));
        assert!(copies.is_empty());
    }

    #[test]
    fn a_frame_whose_clock_stands_replaces_the_copy_of_the_frame_before_it() {
        let mut copies = VecDeque::new();
        for slot in 0..4 {
            queue_copy(&mut copies, copy(5, slot));
        }
        queue_copy(&mut copies, copy(6, 4));
        assert_eq!(frames(&copies), [(5, 3), (6, 4)]);
        assert_eq!(due(&mut copies, 7).map(|c| (c.frame, c.slot)), Some((5, 3)));
    }

    #[test]
    fn a_waiting_map_has_no_answer_and_an_answer_is_taken_once() {
        let map = Mutex::new(Map::Waiting);
        assert_eq!(take_answer(&map), None);
        assert_eq!(take_answer(&map), None);
        *map.lock().unwrap_or_else(PoisonError::into_inner) = Map::Answered(Ok(Vec4::new(0.5, 1.0, 2.0, -0.25)));
        assert_eq!(take_answer(&map), Some(Ok(Vec4::new(0.5, 1.0, 2.0, -0.25))));
        assert!(matches!(take_answer(&map), Some(Err(_))));
        *map.lock().unwrap_or_else(PoisonError::into_inner) = Map::Answered(Err("Device is lost".into()));
        assert_eq!(take_answer(&map), Some(Err("Device is lost".into())));
    }

    #[test]
    fn the_result_reads_as_the_gpu_wrote_it() {
        let bytes: Vec<u8> = [1.0f32, 0.0, 3.0, -0.002].iter().flat_map(|f| f.to_le_bytes()).collect();
        assert_eq!(read_vec4(&bytes), Some(Vec4::new(1.0, 0.0, 3.0, -0.002)));
        assert_eq!(read_vec4(&bytes[..12]), None);
        assert_eq!(read_vec4(&[0; 20]), None);
    }
}
