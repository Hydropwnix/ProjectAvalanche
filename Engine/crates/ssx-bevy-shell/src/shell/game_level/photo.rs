use std::path::PathBuf;

use bevy::prelude::*;
use ssx_ui::game::fe::ava::photo::Moves;

use super::LevelGame;
use crate::shell::game_mode::GameUiRes;
use ssx_bevy_world::camera::FlyCam;
use ssx_bevy_world::camera::chase::{ChaseCamera, fov_near, set_projection};
use ssx_bevy_world::ride::Ride;

const TOP: f32 = 85.0 * std::f32::consts::PI / 180.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub distance: (f32, f32),
    pub elevation: (f32, f32),
    pub fov: (f32, f32),
}

impl Bounds {
    // PORT(choice): the photo camera keeps to what the game's own cameras show (darkloop1's rule: no switch may change
    // what the player sees of the course in play). Its eye stays on a shell about the rider's point: no nearer than the
    // paused eye nor than the normal camera's distance (`FLT_CameraDistance`, 6 m), no farther than the far camera's
    // distance with the avalanche's whole push (`FLT_CameraDistance_Far` + `FLT_CameraAvalancheMaxDistanceOffset`, 9.9
    // + 3 = 12.9 m; a paused view farther out, the reverse camera's, keeps its own), no lower than the paused eye and
    // no higher than 85° (straight above, the look has no up); any yaw; the FOV no wider than the paused view's and no
    // narrower than the game's narrowest preset (`FLT_CameraFOVReversePreset`, 50.01°). Measured on newzeal0903's
    // whiteout (fog end 60 m) over every fifth gameplay step: the best such eye sees 54.7 m of the course ahead (20.1 m
    // within 25 m of the eye), the game's own 1.5P camera at the same steps 55.9 m (20.3 m). The console's pause had no
    // camera.
    pub fn about(distance: f32, elevation: f32, fov: f32, p: &ssx_bevy_world::camera::graph::CameraPresets) -> Self {
        let near = distance.max(p.distance);
        let far = (p.distance_far + p.avalanche_max_distance_offset).max(near);
        let narrow = p.fov_reverse.min(fov);
        Bounds { distance: (near, far), elevation: (elevation, TOP.max(elevation)), fov: (narrow, fov) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub target: Vec3,
    pub yaw: f32,
    pub elevation: f32,
    pub distance: f32,
    pub fov: f32,
    pub near: f32,
    pub bounds: Bounds,
}

impl Orbit {
    pub fn paused(
        eye: Vec3,
        target: Vec3,
        fov: f32,
        near: f32,
        p: &ssx_bevy_world::camera::graph::CameraPresets,
    ) -> Option<Self> {
        let d = eye - target;
        let distance = d.length();
        if !(distance > 1e-3 && distance.is_finite()) {
            return None;
        }
        let elevation = (d.y / distance).clamp(-1.0, 1.0).asin();
        let bounds = Bounds::about(distance, elevation, fov, p);
        let mut o = Orbit { target, yaw: d.z.atan2(d.x), elevation, distance, fov, near, bounds };
        o.apply(Moves::default());
        Some(o)
    }

    pub fn apply(&mut self, m: Moves) -> [bool; 3] {
        let b = self.bounds;
        let clamp = |v: f32, (lo, hi): (f32, f32)| -> (f32, bool) {
            let c = v.clamp(lo, hi);
            (c, c != v)
        };
        self.yaw = (self.yaw + m.yaw).rem_euclid(std::f32::consts::TAU);
        let (distance, at_d) = clamp(self.distance + m.distance, b.distance);
        let (elevation, at_e) = clamp(self.elevation + m.pitch, b.elevation);
        let (fov, at_f) = clamp(self.fov + m.fov, b.fov);
        (self.distance, self.elevation, self.fov) = (distance, elevation, fov);
        [at_d, at_e, at_f]
    }

    pub fn transform(&self) -> Transform {
        let (s, c) = self.elevation.sin_cos();
        let out = Vec3::new(c * self.yaw.cos(), s, c * self.yaw.sin());
        let eye = self.target + out * self.distance;
        let up = if out.y.abs() > 0.999 { -Vec3::new(self.yaw.cos(), 0.0, self.yaw.sin()) } else { Vec3::Y };
        Transform::from_translation(eye).looking_at(self.target, up)
    }
}

fn newly_reached(at: &mut [bool; 3], reached: [bool; 3], m: Moves) -> [bool; 3] {
    let pushed = [m.distance != 0.0, m.pitch != 0.0, m.fov != 0.0];
    let new = std::array::from_fn(|k| reached[k] && !at[k]);
    *at = std::array::from_fn(|k| if pushed[k] { reached[k] } else { at[k] });
    new
}

#[derive(Default)]
pub struct PhotoCamera {
    orbit: Option<Orbit>,
    at: [bool; 3],
    saved: u32,
}

pub fn photo_frame(
    mut commands: Commands,
    mut ui: ResMut<GameUiRes>,
    level: Option<Res<LevelGame>>,
    ride: Option<Res<Ride>>,
    chase: Option<Res<ChaseCamera>>,
    mut photo: Local<PhotoCamera>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<FlyCam>>,
) {
    let Some(fe) = ui.0.fe.as_mut() else { return };
    let target = chase.as_ref().and_then(|c| c.photo_target());
    let offline = level.as_ref().is_some_and(|l| !l.live);
    fe.ava.photo.available = offline && ride.is_some() && target.is_some();
    let (Some(ride), Some(level), Some((moves, shots))) = (ride, level, fe.ava.photo.take()) else {
        if photo.orbit.take().is_some() {
            info!("photo camera: closed; the chase camera's view again");
        }
        return;
    };
    let Some((mut transform, mut projection)) = cameras.iter_mut().next() else { return };
    if photo.orbit.is_none() {
        let (fov, near) = fov_near(&projection);
        let Some(o) = target.and_then(|t| Orbit::paused(transform.translation, t, fov, near, &ride.camera_presets))
        else {
            return;
        };
        let b = o.bounds;
        info!(
            "photo camera: open about ({:.2}, {:.2}, {:.2}); distance {:.2} m in [{:.2}, {:.2}], elevation {:.1}° in \
             [{:.1}°, {:.1}°], FOV {:.2}° in [{:.2}°, {:.2}°]",
            o.target.x,
            o.target.y,
            o.target.z,
            o.distance,
            b.distance.0,
            b.distance.1,
            o.elevation.to_degrees(),
            b.elevation.0.to_degrees(),
            b.elevation.1.to_degrees(),
            o.fov,
            b.fov.0,
            b.fov.1
        );
        *photo = PhotoCamera { orbit: Some(o), at: [false; 3], saved: photo.saved };
    }
    let PhotoCamera { orbit: Some(o), at, saved } = &mut *photo else { return };
    let new = newly_reached(at, o.apply(moves), moves);
    for (name, _) in ["distance", "elevation", "FOV"].into_iter().zip(new).filter(|&(_, n)| n) {
        info!(
            "photo camera: at the bound of its {name} (distance {:.2} m, elevation {:.1}°, FOV {:.2}°)",
            o.distance,
            o.elevation.to_degrees(),
            o.fov
        );
    }
    *transform = o.transform();
    set_projection(&mut projection, o.fov, o.near, ride.camera_presets.far_plane);
    for _ in 0..shots {
        *saved = saved.saturating_add(1);
        let stamp = crate::shell::benchmark::driver::utc(std::time::SystemTime::now()).file_stamp();
        let path: PathBuf = level.shot_dir.join(format!("photo-{stamp}-{saved:03}.png"));
        let (d, e, f) = (o.distance, o.elevation.to_degrees(), o.fov);
        info!("photo camera: picture {saved} at distance {d:.2} m, elevation {e:.1}°, FOV {f:.2}°");
        crate::shell::game_mode::screenshot(&mut commands, path, false);
    }
}

#[cfg(test)]
mod tests;
