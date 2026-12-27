use std::sync::Arc;

use bevy::prelude::*;
use bevy::render::gpu_readback::{ReadbackComplete, ReadbackOnce};
use ssx_gfx::image::ImageData;

use super::gpu::{ReadbackOf, ReadyBoard};
use super::scene::READY_FRAMES;
use super::{ModelViews, RENDER_SLOT, RenderId};

#[derive(Component)]
struct RenderReadback(RenderId, UVec2);

pub(super) fn register(app: &mut App) {
    app.add_observer(on_readback);
}

pub(super) fn request(mut commands: Commands, mut views: ResMut<ModelViews>) {
    let Some(s) = views.slots[RENDER_SLOT].as_mut() else { return };
    let (Some((id, size)), Some(scene)) = (s.render, s.scene.as_ref()) else { return };
    if scene.current() && scene.ready_frames >= READY_FRAMES && !s.reading {
        let of = ReadbackOf { camera: scene.camera, serial: scene.serial };
        commands.spawn((ReadbackOnce::texture(scene.target.clone()), RenderReadback(id, size), of));
        s.reading = true;
    }
}

fn unpad(data: &[u8], size: UVec2) -> Result<Vec<u8>, String> {
    let row = size.x as usize * 4;
    let stride = if size.y > 1 { row.div_ceil(256) * 256 } else { row };
    let need = stride * (size.y as usize).saturating_sub(1) + row;
    if data.len() < need {
        return Err(format!("the readback has {} bytes, {need} wanted", data.len()));
    }
    Ok((0..size.y as usize).flat_map(|y| &data[y * stride..y * stride + row]).copied().collect())
}

fn on_readback(
    done: On<ReadbackComplete>,
    marks: Query<&RenderReadback>,
    board: Res<ReadyBoard>,
    mut views: ResMut<ModelViews>,
    mut commands: Commands,
) {
    let Ok(&RenderReadback(id, size)) = marks.get(done.entity) else { return };
    let ready = board.copied(done.entity) == Some(true);
    commands.entity(done.entity).despawn();
    if !ready {
        if let Some(s) = views.slots[RENDER_SLOT].as_mut().filter(|s| s.render.is_some_and(|r| r.0 == id)) {
            s.reading = false;
        }
        return;
    }
    let image = unpad(&done.data, size).map(|rgba| {
        Arc::new(ImageData { width: size.x, height: size.y, rgba, source: format!("model render {}", id.0) })
    });
    views.finish(id, image);
    if let Some(s) = views.slots[RENDER_SLOT].as_mut().filter(|s| s.render.is_some_and(|r| r.0 == id)) {
        s.closing = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readback_rows_lose_their_padding() {
        let size = UVec2::new(3, 2);
        let mut data = vec![0u8; 256 + 12];
        data[..12].copy_from_slice(&[1; 12]);
        data[256..].copy_from_slice(&[2; 12]);
        let out = unpad(&data, size).unwrap();
        assert_eq!(out.len(), 24);
        assert!(out[..12].iter().all(|&b| b == 1) && out[12..].iter().all(|&b| b == 2));
        assert!(unpad(&data[..100], size).is_err());
        assert_eq!(unpad(&[7; 12], UVec2::new(3, 1)).unwrap(), vec![7; 12]);
    }
}
