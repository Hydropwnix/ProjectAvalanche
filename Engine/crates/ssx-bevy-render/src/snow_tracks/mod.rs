//! Rider snow tracks: the game's deformable snow (`DisplacementRenderObj`) run on the CPU ([`model`], [`raster`]) and
//! handed to the terrain shader as its `LookupTableMap` and `DispTilesMap`; the caster the drawn frame's render state
//! holds, the displacement pass per 60 Hz frame (`Docs/research/terrain-shader.md` §12; the details: §"Moved from the
//! code").

pub mod model;
pub mod raster;

use std::sync::{Arc, Mutex};
use std::time::Instant;

use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::NonSendMarker;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::{Indices, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    Extent3d, Origin3d, ShaderType, TexelCopyBufferLayout, TexelCopyTextureInfo, TextureAspect, TextureDimension,
    TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use bevy::render::renderer::RenderQueue;
use bevy::render::texture::GpuImage;
use bevy::render::{Render, RenderApp, RenderSystems};
use ssx_formats::subd::SubdFile;

use crate::snow_tracks::model::{
    Caster, CasterTransforms, Changes, MAX_TILES, Noise, TEXELS, TILE_WORLD, TileSystem, UNTOUCHED, disp_map,
};
use crate::uploads::{LevelImage, LevelUploads};
use ssx_bevy_core::frame_task::FrameTask;
use ssx_bevy_core::ride_shared::RiderRoot;
use ssx_bevy_core::ride_shared::{CasterContact, RideRenderState, RideRenderSync};

/// The game's render loop rate (LoopRender, [0x820076D4] = 60).
const RENDER_HZ: f32 = 60.0;

/// terrain.wesl's snow-track constants (`g_vTileWorldSizeRecip`,
/// `g_vLookupMapOffset`); `size`: the lookup's dimensions.
#[derive(Clone, Copy, Debug, Default, Reflect, ShaderType)]
pub struct SnowTrackParams {
    pub tile: Vec4,
    pub size: Vec4,
}

#[derive(Clone, Debug)]
pub struct SnowTrackTextures {
    pub lookup: Handle<Image>,
    pub tiles: Handle<Image>,
    pub params: SnowTrackParams,
}

enum Upload {
    Lookup { index: usize, value: u16 },
    Slice { layer: u32, x: u32, y: u32, w: u32, h: u32, bytes: Vec<u8> },
}

/// Shared with the render world: the image handles and the pending copies.
#[derive(Resource, Clone, ExtractResource)]
#[extract_app(RenderApp)]
pub struct SnowTrackGpu {
    lookup: Handle<Image>,
    tiles: Handle<Image>,
    lookup_width: u32,
    uploads: Arc<Mutex<Vec<Upload>>>,
}

#[derive(Resource)]
pub struct SnowTracks {
    /// The tiles and the noise, handed to a task of the compute pool for a frame's displacement passes.
    sim: FrameTask<TrackSim, Passes>,
    /// The lookup table's width (texels).
    lookup_width: u32,
    /// The ride's run the tiles belong to (`Ride::run`): a restart's new run starts from untouched snow.
    run: u32,
    /// 60 Hz render ticks of the ride clock already run.
    ticks: u64,
    /// Smoothed cost of a frame's update, ms (the system's part and the task's); fragments drawn into `VelDispMap`
    /// last time.
    pub update_ms: f32,
    pub fragments: usize,
    frames: u64,
}

/// What a frame's displacement passes change: the tiles, with the displacement noise they read.
struct TrackSim {
    tiles: TileSystem,
    noise: Vec<f32>,
}

/// A frame's passes as the task ran them: `VelDispMap`'s fragments (with a caster), the system's and the task's ms.
struct Passes {
    fragments: Option<usize>,
    system_ms: f32,
    task_ms: f32,
}

/// The world box the lookup table is sized and placed by: the drop's
/// bounds, the control cage's box (0x823FEB90, 0x829260A8).
pub fn drop_world_box<'a>(files: impl IntoIterator<Item = &'a SubdFile>) -> (Vec3, Vec3) {
    let (mut min, mut max) = (Vec3::ZERO, Vec3::ZERO);
    for node in files.into_iter().flat_map(|f| &f.nodes).filter(|n| n.children == [0, 0]) {
        let (c, h) = (Vec3::from_array(node.center), Vec3::from_array(node.half_extents));
        min = min.min(c - h);
        max = max.max(c + h);
    }
    (min, max)
}

impl SnowTracks {
    /// The displacement noise loaded again (the hot reload of `snow_noise_displace`).
    pub fn set_noise(&mut self, noise: Noise) {
        if let Some(sim) = self.sim.settle() {
            sim.noise = noise.tile_sum();
        }
    }

    /// The textures and the simulation for the world box `min`…`max`.
    pub fn new(min: Vec3, max: Vec3, noise: Noise, images: &mut Assets<Image>) -> (SnowTracks, SnowTrackTextures) {
        SnowTracks::from_ahead(TracksAhead::build(min, max, &noise), images)
    }

    /// The tracks made ahead ([`TracksAhead::build`]), their textures added now or queued before.
    pub fn from_ahead(ahead: TracksAhead, images: &mut Assets<Image>) -> (SnowTracks, SnowTrackTextures) {
        let TracksAhead { tiles, noise, lookup, array, params, lookup_width } = ahead;
        let textures =
            SnowTrackTextures { lookup: lookup.into_handle(images), tiles: array.into_handle(images), params };
        let tracks = SnowTracks {
            sim: FrameTask::new(TrackSim { tiles, noise }),
            lookup_width,
            run: 0,
            ticks: 0,
            update_ms: 0.0,
            fragments: 0,
            frames: 0,
        };
        (tracks, textures)
    }
}

/// The snow tracks of one world box made before the level's spawn: the tiles, the noise's sum per tile pixel and the
/// two textures (`LookupTableMap`, `DispTilesMap`), built or handed to the level's queue ([`TracksAhead::queue`]).
pub struct TracksAhead {
    tiles: TileSystem,
    noise: Vec<f32>,
    lookup: LevelImage,
    array: LevelImage,
    params: SnowTrackParams,
    lookup_width: u32,
}

impl TracksAhead {
    /// The tiles and the textures for the world box `min`…`max`, untouched.
    pub fn build(min: Vec3, max: Vec3, noise: &Noise) -> TracksAhead {
        let tiles = TileSystem::new(min, max);
        let (w, h) = (tiles.size.x as u32, tiles.size.y as u32);
        let mut lookup = Image::new(
            Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            TextureDimension::D2,
            vec![0xFF; (w * h * 2) as usize],
            TextureFormat::R16Uint,
            RenderAssetUsages::RENDER_WORLD,
        );
        lookup.sampler = bevy::image::ImageSampler::nearest();
        let texel_bytes: Vec<u8> = UNTOUCHED.repeat(TEXELS * TEXELS * MAX_TILES);
        let mut array = Image::new(
            Extent3d { width: TEXELS as u32, height: TEXELS as u32, depth_or_array_layers: MAX_TILES as u32 },
            TextureDimension::D2,
            texel_bytes,
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::RENDER_WORLD,
        );
        array.texture_view_descriptor =
            Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..default() });
        // terrain_default.fxo normalAndAccumulatedDispMapSampler: CLAMP, linear, no mips
        array.sampler = crate::fx_states::sampler(
            "terrain_default",
            "prelight_gbuffer_4SnowTypes_2BaseSurfaces",
            "normalAndAccumulatedDispMapSampler",
        )
        .and_then(|s| s.image_sampler())
        .unwrap_or_else(|_| bevy::image::ImageSampler::linear());
        let params = SnowTrackParams {
            tile: Vec4::new(1.0 / TILE_WORLD, tiles.offset.x as f32, tiles.offset.y as f32, 0.0),
            size: Vec4::new(w as f32, h as f32, 0.0, 0.0),
        };
        TracksAhead {
            tiles,
            noise: noise.tile_sum(),
            lookup: LevelImage::built(lookup, None),
            array: LevelImage::built(array, None),
            params,
            lookup_width: w,
        }
    }

    /// The two textures into the level's queue (`render::uploads`): the lookup's, then the tiles'.
    pub fn queue(&mut self, uploads: &mut LevelUploads, images: &mut Assets<Image>) {
        self.lookup.queue(uploads, images);
        self.array.queue(uploads, images);
    }
}

/// Registers the update and the GPU copies; `SSX_SNOW_TRACKS=off` (a debug switch) leaves the snow untouched.
pub struct SnowTracksPlugin;

impl Plugin for SnowTracksPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtractResourcePlugin::<SnowTrackGpu>::default());
        if std::env::var("SSX_SNOW_TRACKS").is_ok_and(|v| v == "off") {
            return;
        }
        app.add_systems(PostUpdate, update.after(bevy::transform::TransformSystems::Propagate).after(RideRenderSync))
            .add_systems(Last, finish);
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render.add_systems(Render, upload.in_set(RenderSystems::PrepareResources));
        }
    }
}

pub fn gpu_resource(textures: &SnowTrackTextures, tracks: &SnowTracks) -> SnowTrackGpu {
    SnowTrackGpu {
        lookup: textures.lookup.clone(),
        tiles: textures.tiles.clone(),
        lookup_width: tracks.lookup_width,
        uploads: Arc::new(Mutex::new(Vec::new())),
    }
}

/// The caster of a drawn frame: its render state's (`CharacterRenderObj_SubmitDisplacementCaster` 0x829A7EF0 hands
/// the pass the state's interface +0x80; `DisplacementRenderObj_RenderObject` 0x82FBFF58 reads it through the getters
/// +0x4…+0x34 and skips it while +0x3C is clear, 0x82FC01C4…0x82FC01D8) — the last two steps' interpolated with the
/// drawn pose ([`CasterContact::blend`]).
fn frame_caster(c: &CasterContact) -> Option<Caster> {
    c.active.then_some(Caster {
        orientation: c.orientation,
        prev_orientation: c.prev_orientation,
        contact: c.position,
        prev_contact: c.prev_position,
        ground: c.ground,
        depth: c.depth,
        spray: c.spray,
    })
}

#[allow(clippy::too_many_arguments)]
fn update(
    ride: Option<Res<RideRenderState>>,
    tracks: Option<ResMut<SnowTracks>>,
    gpu: Option<Res<SnowTrackGpu>>,
    roots: Query<Entity, With<RiderRoot>>,
    children: Query<&Children>,
    parts: Query<(&Mesh3d, &GlobalTransform, Option<&SkinnedMesh>, &InheritedVisibility)>,
    joints: Query<&GlobalTransform>,
    meshes: Res<Assets<Mesh>>,
    bindposes: Res<Assets<SkinnedMeshInverseBindposes>>,
) {
    let (Some(ride), Some(mut tracks), Some(gpu)) = (ride, tracks, gpu) else { return };
    let start = Instant::now();
    if tracks.run != ride.run {
        restart(&mut tracks, &gpu, ride.run);
    }
    // the displacement pass of every 60 Hz frame of the ride clock; at most 4 per viewer frame
    let target = (ride.render_time.max(0.0) * RENDER_HZ) as u64;
    let n = target.saturating_sub(tracks.ticks).min(4);
    tracks.ticks = target;
    if n == 0 {
        return;
    }
    let caster = frame_caster(&ride.contact);
    // the rider pose is the same for this frame's passes: its triangles once
    let triangles = caster.map(|_| {
        let (mut positions, mut tris) = (Vec::new(), Vec::new());
        for root in &roots {
            rider_triangles(root, &children, &parts, &joints, &meshes, &bindposes, &mut positions, &mut tris);
        }
        (positions, tris)
    });
    let uploads = gpu.uploads.clone();
    let system_ms = start.elapsed().as_secs_f32() * 1000.0;
    // PORT(choice): the frame's displacement passes (`VelDispMap` and `DispMap` from the rider's triangles, the tiles'
    // passes, the texel copies queued) run as a task of Bevy's compute pool beside the frame's other systems, joined by
    // `finish` in `Last`: the same work in the same order on the same tiles. Run in the system they held PostUpdate's
    // later systems and command syncs behind them; the console ran them in its `DisplacementRenderObj`.
    tracks.sim.spawn(move |sim| {
        let start = Instant::now();
        let disp = caster.zip(triangles.as_ref()).map(|(c, (positions, tris))| {
            let t = CasterTransforms::new(&c);
            let (vel, fragments) = crate::snow_tracks::raster::draw(positions, tris, &t);
            (disp_map(&vel), fragments)
        });
        let mut changes = Changes::default();
        let TrackSim { tiles, noise } = sim;
        for _ in 0..n {
            tiles.begin_frame(&mut changes);
            if let (Some(c), Some((d, _))) = (caster, &disp) {
                tiles.update(&c, d, noise, &mut changes);
            }
        }
        queue_uploads(tiles, &changes, &uploads);
        Passes { fragments: disp.map(|(_, f)| f), system_ms, task_ms: start.elapsed().as_secs_f32() * 1000.0 }
    });
}

/// A restart (`Ride::run` changed): the level's entity was shut down and built again with a new
/// `DisplacementRenderObj` (0x823FF9F8 at 0x823FFC30, 0x823FEB90 at 0x823FF40C) — the tiles as a new one has them
/// ([`TileSystem::restart`]); the new character render state's caster is the ride's (`Ride::respawn`).
fn restart(tracks: &mut SnowTracks, gpu: &SnowTrackGpu, run: u32) {
    tracks.run = run;
    let Some(sim) = tracks.sim.settle() else { return };
    let mut changes = Changes::default();
    sim.tiles.restart(&mut changes);
    queue_uploads(&sim.tiles, &changes, &gpu.uploads);
    info!(
        "snow tracks: the restart's new run starts from untouched snow ({} lookup texels, {} slices cleared)",
        changes.lookup.len(),
        changes.slices.len()
    );
}

/// The frame's displacement passes joined before the frame's extract (their texel copies are queued by then).
// PORT(choice): it runs on the main thread (`NonSendMarker`): a join that waits there, while a pool thread runs the
// passes, takes no thread of Bevy's compute pool from the frame's other systems; the console had no task pool.
fn finish(_main_thread: NonSendMarker, tracks: Option<ResMut<SnowTracks>>) {
    let Some(mut tracks) = tracks else { return };
    if !tracks.sim.pending() {
        return;
    }
    let tracks = &mut *tracks;
    let Some(slices) = tracks.sim.settle().map(|s| s.tiles.slices_in_use()) else { return };
    let Some(passes) = tracks.sim.take_done() else { return };
    if let Some(f) = passes.fragments {
        tracks.fragments = f;
    }
    let ms = passes.system_ms + passes.task_ms;
    tracks.update_ms = if tracks.update_ms == 0.0 { ms } else { tracks.update_ms + 0.05 * (ms - tracks.update_ms) };
    tracks.frames += 1;
    if tracks.frames.is_multiple_of(300) {
        info!(
            "snow tracks: {:.2} ms/frame (smoothed), {} VelDispMap fragments, {} slices in use",
            tracks.update_ms, tracks.fragments, slices
        );
    }
}

/// World-space vertices and triangles of the rider's visible meshes (skinned on the CPU as Bevy's skinning does).
#[allow(clippy::too_many_arguments)]
fn rider_triangles(
    root: Entity,
    children: &Query<&Children>,
    parts: &Query<(&Mesh3d, &GlobalTransform, Option<&SkinnedMesh>, &InheritedVisibility)>,
    joints: &Query<&GlobalTransform>,
    meshes: &Assets<Mesh>,
    bindposes: &Assets<SkinnedMeshInverseBindposes>,
    positions: &mut Vec<Vec3>,
    triangles: &mut Vec<[u32; 3]>,
) {
    for e in children.iter_descendants(root) {
        let Ok((mesh, global, skin, visible)) = parts.get(e) else { continue };
        let Some(mesh) = meshes.get(&mesh.0).filter(|_| visible.get()) else { continue };
        let Some(VertexAttributeValues::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { continue };
        let base = positions.len() as u32;
        match skin {
            Some(skin) => match skinned(mesh, pos, skin, joints, bindposes) {
                Some(w) => positions.extend(w),
                None => continue,
            },
            None => positions.extend(pos.iter().map(|&p| global.transform_point(Vec3::from(p)))),
        }
        let tri = |t: &[u32]| [base + t[0], base + t[1], base + t[2]];
        match mesh.indices() {
            Some(Indices::U16(ix)) => {
                triangles.extend(ix.as_chunks::<3>().0.iter().map(|t| tri(&[t[0] as u32, t[1] as u32, t[2] as u32])))
            }
            Some(Indices::U32(ix)) => triangles.extend(ix.as_chunks::<3>().0.iter().map(|t| tri(t))),
            None => triangles.extend((0..pos.len() as u32 / 3).map(|t| tri(&[3 * t, 3 * t + 1, 3 * t + 2]))),
        }
    }
}

fn skinned(
    mesh: &Mesh,
    pos: &[[f32; 3]],
    skin: &SkinnedMesh,
    joints: &Query<&GlobalTransform>,
    bindposes: &Assets<SkinnedMeshInverseBindposes>,
) -> Option<Vec<Vec3>> {
    let inverse = bindposes.get(&skin.inverse_bindposes)?;
    let mats: Vec<Mat4> = skin
        .joints
        .iter()
        .zip(inverse.iter())
        .map(|(&j, b)| joints.get(j).ok().map(|g| g.to_matrix() * *b))
        .collect::<Option<_>>()?;
    let Some(VertexAttributeValues::Uint16x4(index)) = mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX) else { return None };
    let Some(VertexAttributeValues::Float32x4(weight)) = mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT) else {
        return None;
    };
    Some(
        pos.iter()
            .zip(index)
            .zip(weight)
            .map(|((&p, j), w)| {
                let p = Vec3::from(p);
                (0..4).fold(Vec3::ZERO, |acc, k| {
                    let m = mats.get(j[k] as usize).copied().unwrap_or(Mat4::IDENTITY);
                    acc + w[k] * m.transform_point3(p)
                })
            })
            .collect(),
    )
}

fn queue_uploads(tiles: &TileSystem, changes: &Changes, uploads: &Mutex<Vec<Upload>>) {
    if changes.lookup.is_empty() && changes.slices.is_empty() {
        return;
    }
    let Ok(mut q) = uploads.lock() else { return };
    q.extend(changes.lookup.iter().map(|&(index, value)| Upload::Lookup { index, value }));
    for &(slice, r) in &changes.slices {
        let mut bytes = Vec::with_capacity((r.x1 - r.x0) * (r.y1 - r.y0) * 4);
        for y in r.y0..r.y1 {
            let row = (slice as usize * TEXELS + y) * TEXELS;
            for t in &tiles.slices[row + r.x0..row + r.x1] {
                bytes.extend_from_slice(t);
            }
        }
        let (x, y, w, h) = (r.x0 as u32, r.y0 as u32, (r.x1 - r.x0) as u32, (r.y1 - r.y0) as u32);
        q.push(Upload::Slice { layer: slice as u32, x, y, w, h, bytes });
    }
}

/// Render world: copies the pending texels once the images are on the GPU.
fn upload(gpu: Option<Res<SnowTrackGpu>>, images: Res<RenderAssets<GpuImage>>, queue: Res<RenderQueue>) {
    let Some(gpu) = gpu else { return };
    let (Some(lookup), Some(tiles)) = (images.get(&gpu.lookup), images.get(&gpu.tiles)) else { return };
    let Ok(mut pending) = gpu.uploads.lock() else { return };
    for u in pending.drain(..) {
        match u {
            Upload::Lookup { index, value } => {
                let (x, y) = (index as u32 % gpu.lookup_width, index as u32 / gpu.lookup_width);
                queue.write_texture(
                    TexelCopyTextureInfo {
                        texture: &lookup.texture,
                        mip_level: 0,
                        origin: Origin3d { x, y, z: 0 },
                        aspect: TextureAspect::All,
                    },
                    &value.to_le_bytes(),
                    TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(2), rows_per_image: Some(1) },
                    Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                );
            }
            Upload::Slice { layer, x, y, w, h, bytes } => {
                queue.write_texture(
                    TexelCopyTextureInfo {
                        texture: &tiles.texture,
                        mip_level: 0,
                        origin: Origin3d { x, y, z: layer },
                        aspect: TextureAspect::All,
                    },
                    &bytes,
                    TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
                    Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_formats::subd::SubdNode;

    fn node(center: [f32; 3], half_extents: [f32; 3], children: [u16; 2]) -> SubdNode {
        SubdNode { center, half_extents, index: 0, leaf_count: if children == [0, 0] { 1 } else { 2 }, children }
    }

    #[test]
    fn drop_box_is_the_leaf_union_with_the_origin() {
        // a root over two leaves at x > 0: the drop's zeroed box keeps the origin (0x82923E98)
        let file = SubdFile {
            nodes: vec![
                node([50.0, 0.0, 0.0], [99.0, 99.0, 99.0], [1, 2]),
                node([20.0, 5.0, -10.0], [5.0, 1.0, 2.0], [0, 0]),
                node([40.0, 8.0, 30.0], [3.0, 2.0, 4.0], [0, 0]),
            ],
            leaf_mesh: vec![0, 1],
            meshes: Vec::new(),
        };
        let (min, max) = drop_world_box([&file]);
        assert_eq!(min, Vec3::new(0.0, 0.0, -12.0));
        assert_eq!(max, Vec3::new(43.0, 10.0, 34.0));
    }

    /// 0x82FBFF58: a frame whose render state's flag is clear casts nothing; otherwise the pass reads the interface's
    /// values as the frame interpolated them — the spray as kept, −`VEC_SnowSprayCarving`.
    #[test]
    fn the_frame_casts_its_render_states_caster() {
        let c = CasterContact {
            orientation: Quat::from_rotation_y(0.3),
            prev_orientation: Quat::from_rotation_y(0.2),
            position: Vec3::new(1.0, 2.0, 3.0),
            prev_position: Vec3::new(0.5, 2.0, 2.5),
            ground: Quat::from_rotation_x(0.1),
            spray: Vec3::new(-0.1, 0.0, 0.2),
            depth: 0.25,
            active: true,
        };
        assert!(frame_caster(&CasterContact { active: false, ..c }).is_none());
        let k = frame_caster(&c).expect("an active caster");
        assert_eq!((k.orientation, k.prev_orientation, k.ground), (c.orientation, c.prev_orientation, c.ground));
        assert_eq!((k.contact, k.prev_contact, k.spray, k.depth), (c.position, c.prev_position, c.spray, c.depth));
    }
}
