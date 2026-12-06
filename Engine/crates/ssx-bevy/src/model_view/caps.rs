use bevy::math::UVec2;

pub use ssx_content::live::view::{MAX_PENDING_RENDERS, MAX_RENDER_SIDE, MAX_VIEWS};

// PORT(choice): a model view is at most 2048 pixels on a side and 1920 × 1080 pixels in all (a larger drawn size
// renders at the cap and is scaled up); a view holds 68 bytes a pixel (a 4× multisampled HDR colour and depth, two
// resolved HDR textures and the 8-bit image: 141 MB at the cap); the console had no model view a package could open.
pub const MAX_SIDE: u32 = 2048;
pub const MAX_PIXELS: u64 = 1920 * 1080;
pub const BYTES_PER_PIXEL: u64 = 4 * 8 + 2 * 8 + 4 * 4 + 4;
// PORT(choice): the views and the render together hold at most 512 MiB of GPU memory (their targets by
// [`BYTES_PER_PIXEL`], their subjects' meshes and textures), and one subject draws at most a million triangles from at
// most 256 MiB of textures (measured: a disc rider dressed with a board 14 000 – 16 700 triangles, 0.9 MB of meshes,
// 8.5 – 10.4 MB of textures; the prayer-flag pole object 96 triangles, 0.9 MB of textures); the console had no view.
pub const MAX_GPU_BYTES: u64 = 512 << 20;
pub const MAX_TRIANGLES: u64 = 1_000_000;
pub const MAX_TEXTURE_BYTES: u64 = 256 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SubjectCost {
    pub triangles: u64,
    pub mesh_bytes: u64,
    pub texture_bytes: u64,
}

impl SubjectCost {
    pub fn plus(self, o: SubjectCost) -> SubjectCost {
        SubjectCost {
            triangles: self.triangles.saturating_add(o.triangles),
            mesh_bytes: self.mesh_bytes.saturating_add(o.mesh_bytes),
            texture_bytes: self.texture_bytes.saturating_add(o.texture_bytes),
        }
    }

    pub fn gpu_bytes(&self) -> u64 {
        self.mesh_bytes.saturating_add(self.texture_bytes)
    }

    pub fn over(&self) -> Option<String> {
        if self.triangles > MAX_TRIANGLES {
            return Some(format!("{} triangles; a view draws at most {MAX_TRIANGLES}", self.triangles));
        }
        if self.texture_bytes > MAX_TEXTURE_BYTES {
            return Some(format!("{} bytes of textures; a view holds at most {MAX_TEXTURE_BYTES}", self.texture_bytes));
        }
        None
    }
}

pub fn target_bytes(size: UVec2) -> u64 {
    u64::from(size.x) * u64::from(size.y) * BYTES_PER_PIXEL
}

pub fn render_size(drawn: UVec2) -> UVec2 {
    let (w, h) = (drawn.x.max(1) as f64, drawn.y.max(1) as f64);
    let side = (f64::from(MAX_SIDE) / w.max(h)).min(1.0);
    let area = (MAX_PIXELS as f64 / (w * h)).sqrt().min(1.0);
    let k = side.min(area);
    UVec2::new(((w * k).floor() as u32).max(1), ((h * k).floor() as u32).max(1))
}

pub fn render_request(size: UVec2) -> Result<UVec2, String> {
    if size.x == 0 || size.y == 0 || size.x > MAX_RENDER_SIDE || size.y > MAX_RENDER_SIDE {
        return Err(format!("a render is 1 … {MAX_RENDER_SIDE} pixels on a side, not {} × {}", size.x, size.y));
    }
    Ok(size)
}

pub fn fits_gpu(used: u64, held: u64) -> Result<(), String> {
    match used.checked_add(held) {
        Some(total) if total <= MAX_GPU_BYTES => Ok(()),
        _ => Err(format!(
            "the model views would hold {} bytes of GPU memory; at most {MAX_GPU_BYTES}",
            used.saturating_add(held)
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawn_size_past_the_caps_keeps_its_aspect() {
        assert_eq!(render_size(UVec2::new(640, 360)), UVec2::new(640, 360));
        assert_eq!(render_size(UVec2::new(0, 0)), UVec2::new(1, 1));
        let s = render_size(UVec2::new(3840, 2160));
        assert!(u64::from(s.x) * u64::from(s.y) <= MAX_PIXELS && s.x <= MAX_SIDE);
        assert_eq!((s.x as f32 / s.y as f32 * 9.0).round(), 16.0);
        let tall = render_size(UVec2::new(100, 10_000));
        assert_eq!(tall.y, MAX_SIDE);
    }

    #[test]
    fn a_render_size_is_checked() {
        assert!(render_request(UVec2::new(MAX_RENDER_SIDE, 1)).is_ok());
        assert!(render_request(UVec2::new(MAX_RENDER_SIDE + 1, 1)).is_err());
        assert!(render_request(UVec2::new(0, 4)).is_err());
    }

    #[test]
    fn gpu_memory_and_subjects_are_capped() {
        assert!(fits_gpu(MAX_GPU_BYTES - 1, 1).is_ok());
        assert!(fits_gpu(MAX_GPU_BYTES, 1).is_err());
        assert!(fits_gpu(u64::MAX, 1).is_err());
        assert_eq!(target_bytes(UVec2::new(1920, 1080)), 1920 * 1080 * 68);
        let big = SubjectCost { triangles: MAX_TRIANGLES + 1, ..Default::default() };
        assert!(big.over().is_some());
        assert!(SubjectCost::default().over().is_none());
    }
}
