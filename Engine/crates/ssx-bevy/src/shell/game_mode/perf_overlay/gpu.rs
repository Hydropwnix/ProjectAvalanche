use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use bevy::prelude::*;
use bevy::render::render_resource::{Buffer, BufferDescriptor, BufferUsages, CommandEncoderDescriptor, MapMode};
use bevy::render::renderer::{PendingCommandBuffers, RenderDevice, RenderGraph, RenderGraphSystems, RenderQueue};
use bevy::render::settings::WgpuFeatures;
use bevy::render::{RenderApp, RenderStartup};

const SLOTS: usize = 4;
const BYTES: u64 = 16;
const MAX_FRAME_NS: f64 = 10e9;
const EVERY: u32 = 4;
const UNMAPPED: u8 = 0;
const MAPPED: u8 = 1;
const FAILED: u8 = 2;

#[derive(Default)]
pub(super) struct GpuShared {
    pub on: AtomicBool,
    pub supported: OnceLock<bool>,
    sum_ns: AtomicU64,
    frames: AtomicU32,
}

impl GpuShared {
    pub(super) fn take(&self) -> Option<f32> {
        let frames = self.frames.swap(0, Ordering::AcqRel);
        let sum = self.sum_ns.swap(0, Ordering::AcqRel);
        (frames > 0).then(|| (sum as f64 / f64::from(frames) * 1e-6) as f32)
    }

    fn add(&self, ns: u64) {
        self.sum_ns.fetch_add(ns, Ordering::AcqRel);
        self.frames.fetch_add(1, Ordering::AcqRel);
    }
}

#[derive(Resource, Clone)]
struct Shared(Arc<GpuShared>);

struct Slot {
    read: Buffer,
    mapped: Arc<AtomicU8>,
    pending: bool,
}

#[derive(Resource)]
struct Timer {
    queries: wgpu::QuerySet,
    resolve: Buffer,
    slots: Vec<Slot>,
    period: f32,
    current: Option<usize>,
    map: Option<usize>,
    since: u32,
}

pub(super) fn register(app: &mut App, shared: Arc<GpuShared>) {
    let Some(render) = app.get_sub_app_mut(RenderApp) else {
        let _ = shared.supported.set(false);
        return;
    };
    render.insert_resource(Shared(shared)).add_systems(RenderStartup, init).add_systems(
        RenderGraph,
        (
            begin.in_set(RenderGraphSystems::Begin).before(RenderGraphSystems::Render),
            end.after(RenderGraphSystems::Render).before(RenderGraphSystems::Submit),
            map.in_set(RenderGraphSystems::Finish).after(RenderGraphSystems::Submit),
        ),
    );
}

fn init(mut commands: Commands, device: Res<RenderDevice>, queue: Res<RenderQueue>, shared: Res<Shared>) {
    let needed = WgpuFeatures::TIMESTAMP_QUERY | WgpuFeatures::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    let supported = device.features().contains(needed);
    let _ = shared.0.supported.set(supported);
    if !supported {
        info!("performance overlay: the adapter has no timestamp queries inside encoders: no GPU time");
        return;
    }
    let buffer = |label, usage| {
        device.create_buffer(&BufferDescriptor { label: Some(label), size: BYTES, usage, mapped_at_creation: false })
    };
    let queries = device.wgpu_device().create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("ssx_overlay_gpu"),
        ty: wgpu::QueryType::Timestamp,
        count: 2,
    });
    let slots = (0..SLOTS)
        .map(|_| Slot {
            read: buffer("ssx_overlay_gpu_read", BufferUsages::COPY_DST | BufferUsages::MAP_READ),
            mapped: Arc::default(),
            pending: false,
        })
        .collect();
    commands.insert_resource(Timer {
        queries,
        resolve: buffer("ssx_overlay_gpu_resolve", BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC),
        slots,
        period: queue.get_timestamp_period(),
        current: None,
        map: None,
        since: 0,
    });
}

fn begin(
    timer: Option<ResMut<Timer>>,
    shared: Res<Shared>,
    device: Res<RenderDevice>,
    mut pending: ResMut<PendingCommandBuffers>,
) {
    let Some(mut timer) = timer else { return };
    let period = f64::from(timer.period);
    for slot in &mut timer.slots {
        match slot.mapped.load(Ordering::Acquire) {
            MAPPED => {}
            FAILED => {
                warn!("performance overlay: the GPU time's read-back could not be mapped, the frame is left out");
                slot.pending = false;
                slot.mapped.store(UNMAPPED, Ordering::Release);
                continue;
            }
            _ => continue,
        }
        if slot.pending {
            let ticks = slot.read.slice(..).get_mapped_range().map(|view| {
                let (chunks, _) = view.as_chunks::<8>();
                chunks.first().zip(chunks.get(1)).map(|(a, b)| (u64::from_le_bytes(*a), u64::from_le_bytes(*b)))
            });
            match ticks {
                Ok(Some((a, b))) if b >= a => {
                    let ns = (b - a) as f64 * period;
                    if ns.is_finite() && ns < MAX_FRAME_NS {
                        shared.0.add(ns as u64);
                    }
                }
                Ok(_) => {}
                Err(e) => warn!("performance overlay: the GPU time's read-back failed, the frame is left out: {e}"),
            }
            slot.pending = false;
        }
        slot.read.unmap();
        slot.mapped.store(UNMAPPED, Ordering::Release);
    }
    timer.current = None;
    if !shared.0.on.load(Ordering::Relaxed) {
        return;
    }
    timer.since += 1;
    if timer.since < EVERY {
        return;
    }
    let Some(free) = timer.slots.iter().position(|s| !s.pending) else { return };
    timer.since = 0;
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor { label: Some("ssx_overlay_gpu_begin") });
    encoder.write_timestamp(&timer.queries, 0);
    pending.push([encoder.finish()]);
    timer.current = Some(free);
}

fn end(timer: Option<ResMut<Timer>>, device: Res<RenderDevice>, mut pending: ResMut<PendingCommandBuffers>) {
    let Some(mut timer) = timer else { return };
    let Some(slot) = timer.current.take() else { return };
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor { label: Some("ssx_overlay_gpu_end") });
    encoder.write_timestamp(&timer.queries, 1);
    encoder.resolve_query_set(&timer.queries, 0..2, &timer.resolve, 0);
    encoder.copy_buffer_to_buffer(&timer.resolve, 0, &timer.slots[slot].read, 0, BYTES);
    pending.push([encoder.finish()]);
    timer.slots[slot].pending = true;
    timer.map = Some(slot);
}

fn map(timer: Option<ResMut<Timer>>) {
    let Some(mut timer) = timer else { return };
    let Some(slot) = timer.map.take() else { return };
    let mapped = timer.slots[slot].mapped.clone();
    timer.slots[slot]
        .read
        .slice(..)
        .map_async(MapMode::Read, move |r| mapped.store(if r.is_ok() { MAPPED } else { FAILED }, Ordering::Release));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mean_of_the_frames_read_back() {
        let s = GpuShared::default();
        assert_eq!(s.take(), None);
        s.add(4_000_000);
        s.add(6_000_000);
        assert_eq!(s.take(), Some(5.0));
        assert_eq!(s.take(), None);
    }
}
