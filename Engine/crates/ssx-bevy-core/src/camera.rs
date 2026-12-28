//! The game camera's projection ([`GameProjection`]) and its planes, shared by the cameras (`ssx_bevy_world::camera`)
//! and the renderer's views (pull request #185: out of the world's `camera` module).

use bevy::camera::{CameraProjection, SubCameraView};
use bevy::math::Vec3A;
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_component::ExtractComponent;

/// The game's near plane (m): `FLT_CameraNearPlaneGroundPreset`, the camera's channel 7 before
/// `CameraPostUpdatePhysicsQueries` moves it in front of geometry (`chase::collision::post_update_near`).
pub const GAME_NEAR: f32 = 0.5;
/// The game's far plane (m): `FLT_CameraFarPlanePreset` (the rig default is 1000).
pub const GAME_FAR: f32 = 8000.0;
/// The game's horizontal FOV at rest (degrees): `FLT_CameraFOVMinPreset (90) + 1.2 · (6 − 6.4)`.
pub const GAME_REST_HFOV_DEG: f32 = 89.52;
/// `FLT_CameraViewAspectRatio` (16:9).
pub const GAME_ASPECT: f32 = 16.0 / 9.0;

/// The game camera's perspective: horizontal FOV, symmetric right-handed D3D (`CameraView_ProjectionKernel`
/// 0x82D9E088 → 0x82DF45E0), depth reversed for Bevy (`Docs/research/camera.md` §9).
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
    /// The half extents of the view at distance 1 (horizontal, vertical): the game's horizontal FOV on its 16:9 view;
    /// a window wider than 16:9 widens it sideways (the 16:9 view's height kept), a narrower one shows more above
    /// and below (its width kept).
    pub fn tan_half(&self) -> (f32, f32) {
        let h = (self.hfov_deg.to_radians() * 0.5).tan();
        if self.aspect > GAME_ASPECT {
            // Docs/research/camera.md §11
            // PORT(choice): a window wider than 16:9 widens the view sideways ("Hor+"), the 16:9 view's vertical FOV
            // kept; the console never drew wider than 16:9: its aspect is the asset value `FLT_CameraViewAspectRatio`
            // 1.7777778 (anim_all.cba; the asset id 0a4bae12-3345ce4d-88e7fcc2-6ff49954 is nowhere in the executable,
            // no code sets it from the display) and the projection takes the FOV horizontally (`FovIsHorizontal`,
            // 0x82DF45E0).
            let v = h / GAME_ASPECT;
            (v * self.aspect, v)
        } else {
            // TODO(guess): narrower than 16:9 (4:3, 16:10) the horizontal FOV is kept and more shows above and below;
            // the console put the same 16:9 projection (`FLT_CameraViewAspectRatio` 1.7777778) into the 960 × 720
            // back buffer of a 4:3 display (0x82FB57A0) and how that buffer reached the screen (letterboxed or
            // stretched) was not traced; settle: a 4:3 console capture or the video scaler setup after 0x82FB57A0.
            (h, h / self.aspect)
        }
    }

    /// Off-centre perspective for the view-space box at the near plane, depth 1 at `near` and 0 at `far`.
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
        // y grows downwards in the sub-view offsets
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
        // the order Bevy's cascade code needs: bottom right, top right, top left, bottom left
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The view at every ratio the port is checked at: 16:9 exactly the game's; wider the 16:9 view's height kept and
    /// the width grown with the window ("Hor+", no stretch: one view unit is as wide as tall); narrower the width kept.
    #[test]
    fn the_view_at_each_ratio() {
        let game = GameProjection::default().tan_half();
        let at = |w: f32, h: f32| GameProjection { aspect: w / h, ..default() }.tan_half();
        assert_eq!(at(1920.0, 1080.0), game);
        assert_eq!(at(1280.0, 720.0), game);
        for (w, h) in [(2560.0, 1080.0), (3440.0, 1440.0), (5120.0, 1440.0)] {
            let (th, tv) = at(w, h);
            assert_eq!(tv, game.1, "{w}x{h}: the 16:9 height");
            assert!((th / tv - w / h).abs() < 1e-5, "{w}x{h}: square view units");
            assert!(th > game.0);
        }
        for (w, h) in [(1024.0, 768.0), (1280.0, 800.0)] {
            let (th, tv) = at(w, h);
            assert_eq!(th, game.0, "{w}x{h}: the game's width");
            assert!(tv > game.1 && (th / tv - w / h).abs() < 1e-5);
        }
        // 21:9 (2560 × 1080): 89.52° → 105.8° across, 58.3° up and down as at 16:9; 32:9: 126.5° across
        let deg = |t: f32| (2.0 * t.atan()).to_degrees();
        let (th, tv) = at(2560.0, 1080.0);
        assert!((deg(th) - 105.80).abs() < 0.05 && (deg(tv) - 58.31).abs() < 0.05, "{} {}", deg(th), deg(tv));
        assert!((deg(at(5120.0, 1440.0).0) - 126.48).abs() < 0.05);
    }
}

/// Marks the camera the post chain runs on (it is given `Hdr` and no Bevy tonemapping).
#[derive(Component, Clone, Copy, Debug, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct GamePostCamera;

/// Marks the cameras that draw the equipment's icons and the riders' portraits off screen: they see their own layer
/// only.
#[derive(Component)]
pub struct IconStudioCamera;
