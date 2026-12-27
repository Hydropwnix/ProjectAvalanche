pub mod chase;
pub mod graph;
pub mod schedules;

use std::f32::consts::FRAC_PI_2;

use bevy::camera::Hdr;
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::light::cluster::ClusterConfig;
use bevy::prelude::*;
use bevy::render::render_resource::TextureUsages;
use bevy::render::view::NoIndirectDrawing;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use crate::render::post::{GamePostCamera, PostSettings};
use crate::render::terrain::{Bounds, LoadedTrack};

const LOOK_SENSITIVITY: f32 = 0.003;
const MAX_PITCH: f32 = FRAC_PI_2 - 0.01;
const FAST_MULTIPLIER: f32 = 5.0;
const WHEEL_STEP: f32 = 1.2;
const PIXELS_PER_NOTCH: f32 = 50.0;
const SPEED_RANGE: (f32, f32) = (1.0, 20_000.0);

pub use ssx_bevy_core::{GAME_ASPECT, GAME_FAR, GAME_NEAR, GAME_REST_HFOV_DEG, GameProjection};

#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub position: Vec3,
    pub target: Vec3,
}

pub fn initial_pose(track: &LoadedTrack, position: Option<Vec3>, target: Option<Vec3>, aspect: f32) -> Pose {
    let target = target.unwrap_or_else(|| track.bounds.center());
    let position = position.unwrap_or_else(|| {
        let back = DEFAULT_VIEW_BACK.normalize();
        target + back * framing_distance(track.vertices(), target, back, aspect)
    });
    Pose { position, target }
}

pub const DEFAULT_VIEW_BACK: Vec3 = Vec3::new(-0.6, 0.55, 0.6);

fn framing_distance(points: impl Iterator<Item = Vec3>, target: Vec3, back: Vec3, aspect: f32) -> f32 {
    let forward = -back;
    let right = forward.cross(Vec3::Y).normalize();
    let up = right.cross(forward);
    let (tan_h, tan_v) = GameProjection { aspect, ..default() }.tan_half();
    let distance = points
        .map(|p| {
            let offset = p - target;
            let depth = offset.dot(forward);
            (offset.dot(right).abs() / tan_h).max(offset.dot(up).abs() / tan_v) - depth
        })
        .fold(0.0, f32::max);
    distance * 1.15
}

#[derive(Component, Debug)]
pub struct FlyCam {
    yaw: f32,
    pitch: f32,
    pub speed: f32,
}

impl FlyCam {
    pub fn sync_to(&mut self, rotation: Quat) {
        let (yaw, pitch, _) = rotation.to_euler(EulerRot::YXZ);
        self.yaw = yaw;
        self.pitch = pitch.clamp(-MAX_PITCH, MAX_PITCH);
    }
}

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraMode {
    Fly,
    Chase,
}

pub fn fly_active(mode: Option<Res<CameraMode>>) -> bool {
    mode.is_none_or(|m| *m == CameraMode::Fly)
}

#[derive(Resource, Clone, Copy, Debug)]
pub struct CameraStart {
    pub pose: Pose,
    pub bounds: Bounds,
}

pub struct FlyCameraPlugin;

impl Plugin for FlyCameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(schedules::CameraSchedulesPlugin);
        app.add_systems(
            crate::shell::level::LevelStartup,
            (|commands: Commands, start: Res<CameraStart>, post: Option<Res<PostSettings>>| {
                spawn_camera(commands, start.pose, start.bounds, post.is_some())
            })
            .run_if(resource_exists::<CameraStart>),
        );
    }
}

fn spawn_camera(mut commands: Commands, pose: Pose, bounds: Bounds, game_post: bool) {
    let transform = Transform::from_translation(pose.position).looking_at(pose.target, Vec3::Y);
    let (yaw, pitch, _) = transform.rotation.to_euler(EulerRot::YXZ);
    let extent = bounds.size().length();
    let farthest = (0..8)
        .map(|i| {
            let pick = |bit: usize, lo: f32, hi: f32| if i & bit == 0 { lo } else { hi };
            let (lo, hi) = (bounds.min, bounds.max);
            Vec3::new(pick(1, lo.x, hi.x), pick(2, lo.y, hi.y), pick(4, lo.z, hi.z)).distance(pose.position)
        })
        .fold(0.0, f32::max);
    let projection = GameProjection { far: GAME_FAR.max(farthest * 1.05), ..default() };
    let mut camera = commands.spawn((
        Camera3d {
            depth_texture_usages: (TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING).into(),
            ..default()
        },
        Projection::custom(projection),
        transform,
        FlyCam { yaw, pitch, speed: (extent / 20.0).clamp(SPEED_RANGE.0, SPEED_RANGE.1) },
        // PORT(choice): direct draws with CPU culling (`NoIndirectDrawing`), not Bevy 0.20's GPU-driven path (indirect
        // multi-draws, the meshes' data and culling prepared on the GPU). Its draws do merge (Mount Eddie's opaque
        // phase 7–22 multi-draw batch sets against 139–571 direct draws), but Bevy writes every batch set's bin buffers
        // and the preprocessing's bind groups again on every frame for every view (the main view, the sun's four
        // cascades). Re-measured 2026-11-17 on Mount Eddie (1080p, `--benchmark`, all cores): direct 13.9 ms a frame,
        // render thread 12.3; GPU-driven 22.6 and 21.3. How the console issued its draws is not the port's to copy:
        // how the game runs is the port's choice, only its picture and play are the original's.
        NoIndirectDrawing,
        ClusterConfig::None,
    ));
    if game_post {
        camera.insert((Hdr, Tonemapping::None, DebandDither::Disabled, GamePostCamera));
    }
}

pub(crate) fn look(
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    mut cameras: Query<(&mut Transform, &mut FlyCam)>,
) {
    if buttons.just_pressed(MouseButton::Right) {
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
    }
    if buttons.just_released(MouseButton::Right) {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
    }
    if !buttons.pressed(MouseButton::Right) || motion.delta == Vec2::ZERO {
        return;
    }
    for (mut transform, mut cam) in &mut cameras {
        cam.yaw -= motion.delta.x * LOOK_SENSITIVITY;
        cam.pitch = (cam.pitch - motion.delta.y * LOOK_SENSITIVITY).clamp(-MAX_PITCH, MAX_PITCH);
        transform.rotation = Quat::from_euler(EulerRot::YXZ, cam.yaw, cam.pitch, 0.0);
    }
}

pub(crate) fn fly(time: Res<Time>, keys: Res<ButtonInput<KeyCode>>, mut cameras: Query<(&mut Transform, &FlyCam)>) {
    let axis = |pos, neg| f32::from(u8::from(keys.pressed(pos))) - f32::from(u8::from(keys.pressed(neg)));
    let fast = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    for (mut transform, cam) in &mut cameras {
        let direction = transform.forward() * axis(KeyCode::KeyW, KeyCode::KeyS)
            + transform.right() * axis(KeyCode::KeyD, KeyCode::KeyA)
            + Vec3::Y * axis(KeyCode::KeyE, KeyCode::KeyQ);
        if direction == Vec3::ZERO {
            continue;
        }
        let speed = if fast { cam.speed * FAST_MULTIPLIER } else { cam.speed };
        transform.translation += direction.normalize() * speed * time.delta_secs();
    }
}

pub(crate) fn adjust_speed(scroll: Res<AccumulatedMouseScroll>, mut cameras: Query<&mut FlyCam>) {
    let notches = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / PIXELS_PER_NOTCH,
    };
    if notches == 0.0 {
        return;
    }
    for mut cam in &mut cameras {
        cam.speed = (cam.speed * WHEEL_STEP.powf(notches)).clamp(SPEED_RANGE.0, SPEED_RANGE.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let deg = |t: f32| (2.0 * t.atan()).to_degrees();
        let (th, tv) = at(2560.0, 1080.0);
        assert!((deg(th) - 105.80).abs() < 0.05 && (deg(tv) - 58.31).abs() < 0.05, "{} {}", deg(th), deg(tv));
        assert!((deg(at(5120.0, 1440.0).0) - 126.48).abs() < 0.05);
    }
}
