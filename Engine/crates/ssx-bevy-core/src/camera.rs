use bevy::camera::{CameraProjection, SubCameraView};
use bevy::math::Vec3A;
use bevy::prelude::*;

pub const GAME_NEAR: f32 = 0.5;
pub const GAME_FAR: f32 = 8000.0;
pub const GAME_REST_HFOV_DEG: f32 = 89.52;
pub const GAME_ASPECT: f32 = 16.0 / 9.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameProjection {
    pub hfov_deg: f32,
    pub aspect: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for GameProjection {
    fn default() -> Self {
        Self { hfov_deg: GAME_REST_HFOV_DEG, aspect: GAME_ASPECT, near: GAME_NEAR, far: GAME_FAR }
    }
}

impl GameProjection {
    pub fn tan_half(&self) -> (f32, f32) {
        let h = (self.hfov_deg.to_radians() * 0.5).tan();
        if self.aspect > GAME_ASPECT {
            let v = h / GAME_ASPECT;
            (v * self.aspect, v)
        } else {
            (h, h / self.aspect)
        }
    }

    fn off_centre(&self, left: f32, right: f32, bottom: f32, top: f32) -> Mat4 {
        let (n, f) = (self.near, self.far);
        let r = n / (f - n);
        Mat4::from_cols(
            Vec4::new(2.0 * n / (right - left), 0.0, 0.0, 0.0),
            Vec4::new(0.0, 2.0 * n / (top - bottom), 0.0, 0.0),
            Vec4::new((right + left) / (right - left), (top + bottom) / (top - bottom), r, -1.0),
            Vec4::new(0.0, 0.0, r * f, 0.0),
        )
    }
}

impl CameraProjection for GameProjection {
    fn get_clip_from_view(&self) -> Mat4 {
        let (th, tv) = self.tan_half();
        let (x, y) = (th * self.near, tv * self.near);
        self.off_centre(-x, x, -y, y)
    }

    fn get_clip_from_view_for_sub(&self, sub: &SubCameraView) -> Mat4 {
        let (th, tv) = self.tan_half();
        let (x, y) = (th * self.near, tv * self.near);
        let full = sub.full_size.as_vec2();
        let size = sub.size.as_vec2();
        let oy = full.y - (sub.offset.y + size.y);
        let l = -x + 2.0 * x * sub.offset.x / full.x;
        let r = -x + 2.0 * x * (sub.offset.x + size.x) / full.x;
        let b = -y + 2.0 * y * oy / full.y;
        let t = -y + 2.0 * y * (oy + size.y) / full.y;
        self.off_centre(l, r, b, t)
    }

    fn update(&mut self, width: f32, height: f32) {
        if width > 0.0 && height > 0.0 {
            self.aspect = width / height;
        }
    }

    fn far(&self) -> f32 {
        self.far
    }

    fn get_frustum_corners(&self, z_near: f32, z_far: f32) -> [Vec3A; 8] {
        let (th, tv) = self.tan_half();
        let corner = |z: f32, sx: f32, sy: f32| Vec3A::new(sx * z.abs() * th, sy * z.abs() * tv, z);
        [
            corner(z_near, 1.0, -1.0),
            corner(z_near, 1.0, 1.0),
            corner(z_near, -1.0, 1.0),
            corner(z_near, -1.0, -1.0),
            corner(z_far, 1.0, -1.0),
            corner(z_far, 1.0, 1.0),
            corner(z_far, -1.0, 1.0),
            corner(z_far, -1.0, -1.0),
        ]
    }
}
