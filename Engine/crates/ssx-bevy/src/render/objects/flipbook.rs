//! Flipbook materials: a glTF material with `ava_flipbook: [frames, fps]` holds its base colour texture's frames
//! side by side; its UV transform shows one at a time, turning the page at the frame rate (a map's animated signs and
//! screens, Tricky's texture flipbooks).
//!
// PORT(choice): the game's own texture animation (object_texture_anim.fx) is not drawn ("no UV animation"); a
// flipbook is this engine's, for map materials that name one.
use std::sync::Mutex;

use bevy::math::{Affine2, Vec2};
use bevy::prelude::*;

use super::material::ObjectMaterial;

struct Book {
    material: AssetId<ObjectMaterial>,
    frames: f32,
    fps: f32,
    uv_scale: Vec2,
    shown: i32,
}

/// The flipbook materials made so far (filled where the materials are added, read each frame).
static BOOKS: Mutex<Vec<Book>> = Mutex::new(Vec::new());

/// Notes a flipbook material just added.
pub(super) fn track(handle: &Handle<ObjectMaterial>, frames: f32, fps: f32, uv_scale: Vec2) {
    if let Ok(mut b) = BOOKS.lock() {
        b.push(Book { material: handle.id(), frames, fps, uv_scale, shown: 0 });
    }
}

/// The UV transform that shows frame `k` of `frames`.
pub(super) fn page(frames: f32, k: i32, uv_scale: Vec2) -> Affine2 {
    Affine2::from_translation(Vec2::new(k as f32 / frames, 0.0))
        * Affine2::from_scale(uv_scale * Vec2::new(1.0 / frames, 1.0))
}

pub(super) fn turn_pages(time: Res<Time>, mut materials: ResMut<Assets<ObjectMaterial>>) {
    let Ok(mut books) = BOOKS.lock() else { return };
    if books.is_empty() {
        return;
    }
    let t = time.elapsed_secs();
    books.retain_mut(|b| {
        let k = ((t * b.fps) as i64).rem_euclid(b.frames as i64) as i32;
        if k == b.shown {
            return materials.contains(b.material);
        }
        let Some(mut m) = materials.get_mut(b.material) else { return false };
        m.base.uv_transform = page(b.frames, k, b.uv_scale);
        b.shown = k;
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_shows_its_frame_of_the_strip() {
        let p = page(4.0, 2, Vec2::ONE);
        assert!((p.transform_point2(Vec2::ZERO) - Vec2::new(0.5, 0.0)).length() < 1e-6);
        assert!((p.transform_point2(Vec2::ONE) - Vec2::new(0.75, 1.0)).length() < 1e-6);
    }
}
